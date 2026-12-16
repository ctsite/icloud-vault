import { describe, expect, it } from 'vitest'

import type { AccountSummary, FreeSpaceRun } from '@/api/types'
import { defaultCriteria } from '@/api/model/free-space'
import i18n from '@/i18n'

import {
  allowsFreeing,
  chosen,
  conditionLabels,
  formatAgo,
  formatDuration,
  formatMonth,
  runToShow,
  startingAccount,
  toggle,
  typedState,
} from './flow'

const en = i18n.getFixedT('en')
const zh = i18n.getFixedT('zh-TW')

function run(partial: Partial<FreeSpaceRun> & { id: string }): FreeSpaceRun {
  return {
    account: { id: 'a_ming', name: "Ming's iCloud", appleId: 'ming@example.com' },
    state: 'finished',
    outcome: 'done',
    createdAt: '2026-11-24T01:00:00Z',
    startsAt: '2026-11-24T01:00:10Z',
    finishedAt: '2026-11-24T01:04:22Z',
    startedBy: { id: 'u_ming', username: 'ming', displayName: 'Ming Wang', avatarColor: 0 },
    total: 10,
    bytes: 100,
    takenFrom: null,
    takenTo: null,
    moved: 10,
    movedBytes: 100,
    batchSize: 200,
    batches: [],
    stopRequested: false,
    notMoved: [],
    clearsAt: null,
    dismissed: false,
    retryOf: null,
    ...partial,
  }
}

function account(partial: Partial<AccountSummary> & { id: string }): AccountSummary {
  return {
    name: partial.id,
    appleId: `${partial.id}@example.com`,
    owner: { id: 'u_ming', username: 'ming', displayName: 'Ming Wang', avatarColor: 0 },
    viewers: [],
    access: 'owner',
    status: 'ok',
    statusSince: null,
    statusDetail: null,
    syncWait: null,
    itemCount: 0,
    lastSuccessAt: null,
    nextRunAt: null,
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
    ...partial,
  }
}

describe('what is chosen', () => {
  it('subtracts what was left out by hand, with its size', () => {
    let excluded = toggle({}, 'a', 4_000_000)
    excluded = toggle(excluded, 'b', 6_000_000)
    expect(chosen({ count: 2_150, bytes: 38_300_000_000 }, excluded)).toEqual({
      count: 2_148,
      bytes: 38_290_000_000,
      left: 2,
    })
    expect(chosen({ count: 2, bytes: 10 }, toggle(excluded, 'a', 4_000_000)).left).toBe(1)
  })
})

describe('the typed number', () => {
  it('compares digit by digit, ignoring separators', () => {
    expect(typedState('', 2148)).toEqual({ kind: 'empty' })
    expect(typedState('21', 2148)).toEqual({ kind: 'partial', missing: 2 })
    expect(typedState('2149', 2148)).toEqual({ kind: 'wrong' })
    expect(typedState('2,148', 2148)).toEqual({ kind: 'match' })
    expect(typedState(' 2 148 ', 2148)).toEqual({ kind: 'match' })
    expect(typedState('21480', 2148)).toEqual({ kind: 'wrong' })
    expect(typedState('abc', 2148)).toEqual({ kind: 'wrong' })
  })
})

describe('which run to show on return', () => {
  const now = Date.parse('2026-11-24T02:00:00Z')

  it('shows the account’s run in progress first', () => {
    const runs = [run({ id: 'old' }), run({ id: 'live', state: 'running', finishedAt: null })]
    expect(runToShow(runs, 'a_ming', now)?.id).toBe('live')
  })

  it('shows the newest result of the last day until it is dismissed', () => {
    expect(runToShow([run({ id: 'r1' })], 'a_ming', now)?.id).toBe('r1')
    expect(runToShow([run({ id: 'r1', dismissed: true })], 'a_ming', now)).toBeNull()
    expect(runToShow([run({ id: 'r1', state: 'cancelled' })], 'a_ming', now)).toBeNull()
    expect(runToShow([run({ id: 'r1' })], 'a_ming', now + 25 * 3_600_000)).toBeNull()
    expect(runToShow([run({ id: 'r1' })], 'a_other', now)).toBeNull()
  })

  it('starts with an account that has a run in progress, else one that allows freeing', () => {
    const owned = [
      account({ id: 'a_old', status: 'disabled' }),
      account({ id: 'a_ming' }),
      account({ id: 'a_mirror', mode: 'mirror' }),
    ]
    expect(startingAccount(owned, [])).toBe('a_ming')
    expect(
      startingAccount(owned, [
        run({ id: 'x', state: 'countdown', account: { id: 'a_mirror', name: '', appleId: '' } }),
      ]),
    ).toBe('a_mirror')
    expect(startingAccount([account({ id: 'a_old', status: 'disabled' })], [])).toBe('a_old')
    expect(startingAccount([], [])).toBeNull()
    expect(allowsFreeing(account({ id: 'x', status: 'needs_reauth' }))).toBe(false)
    expect(allowsFreeing(account({ id: 'x', status: 'error' }))).toBe(true)
  })
})

describe('words and numbers', () => {
  it('writes durations as people say them', () => {
    expect(formatDuration(en, 252_000)).toBe('4 min 12 s')
    expect(formatDuration(en, 40_000)).toBe('40 s')
    expect(formatDuration(en, 3_900_000)).toBe('1 h 5 min')
    expect(formatDuration(zh, 252_000)).toBe(
      zh('{minutes} min {seconds} s', { minutes: 4, seconds: 12 }),
    )
  })

  it('writes months and how long ago', () => {
    expect(formatMonth('2019-03-08T10:00:00Z', 'en')).toBe('Mar 2019')
    const now = Date.parse('2026-11-24T00:00:00Z')
    expect(formatAgo('2026-07-20T00:00:00Z', now, 'en')).toBe('4 months ago')
    expect(formatAgo('2026-11-21T00:00:00Z', now, 'en')).toBe('3 days ago')
    expect(formatAgo('2026-11-24T00:00:00Z', now, 'en')).toBe('1 day ago')
  })

  it('lists the conditions as labels', () => {
    expect(conditionLabels(en, defaultCriteria, 100_000_000)).toEqual([
      'Over a year ago',
      'No favourites',
      'No shared library',
    ])
    expect(
      conditionLabels(
        en,
        {
          ...defaultCriteria,
          taken: 'two_years',
          kind: 'videos',
          largeOnly: true,
          includeShared: true,
        },
        100_000_000,
      ),
    ).toEqual(['Over two years ago', 'Videos only', 'Larger than 100 MB', 'No favourites'])
  })
})
