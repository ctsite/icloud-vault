import { describe, expect, it } from 'vitest'

import {
  countByFilter,
  daysUntil,
  downloadPercent,
  formatComing,
  formatInDays,
  formatPast,
  inFilter,
  matchesQuery,
  runMinutes,
} from './format'
import {
  durationText,
  foldersBusy,
  frequencyText,
  moveDurationText,
  nextLine,
  runResult,
  scheduleText,
  startedLine,
  timeLeftText,
} from './text'

import type { AccountSummary, Schedule, SyncProgress, SyncRun } from '@/api/types'
import i18n from '@/i18n'
import zhTW from '@/i18n/locales/zh-TW.json'
import { fillPlaceholders } from '@/i18n/spacing'
import { formatDate, formatDateTime } from '@/lib/format'

const en = i18n.getFixedT('en')
const zh = i18n.getFixedT('zh-TW')

/** The Traditional Chinese for an English text, from the translation file. */
function zhText(english: string, vars: Record<string, string | number> = {}): string {
  const text = (zhTW as Record<string, string>)[english]
  if (text === undefined) throw new Error(`no Traditional Chinese for ${english}`)
  return fillPlaceholders(text, vars, 'zh-TW')
}

function account(partial: Partial<AccountSummary>): AccountSummary {
  return {
    id: 'a_x',
    name: "Ming's iCloud",
    appleId: 'ming.wang@example.com',
    owner: { id: 'u_ming', username: 'ming', displayName: 'Ming Wang', avatarColor: 0 },
    viewers: [],
    access: 'owner',
    status: 'ok',
    statusSince: null,
    statusDetail: null,
    syncWait: null,
    itemCount: 10,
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

const progress: SyncProgress = {
  runId: 'r',
  stage: 'downloading',
  state: 'running',
  cause: 'manual',
  startedAt: '2026-11-24T02:05:00Z',
  startedBy: { id: 'u_ming', username: 'ming', displayName: 'Ming Wang', avatarColor: 0 },
  done: 31,
  total: 50,
  bytesDownloaded: 0,
  bytesPerSecond: 6_800_000,
  secondsLeft: 70,
  currentFile: null,
  files: null,
  waitingUntil: null,
}

describe('the accounts filter', () => {
  const accounts = [
    account({ id: 'a', status: 'ok' }),
    account({ id: 'b', status: 'needs_reauth' }),
    account({ id: 'c', status: 'error' }),
    account({ id: 'd', status: 'syncing' }),
    account({ id: 'e', status: 'new' }),
    account({ id: 'f', status: 'disabled' }),
    account({ id: 'g', status: 'ok', heldCount: 1_240 }),
    account({
      id: 'h',
      status: 'ok',
      files: {
        enabled: true,
        state: 'ok',
        fileCount: 900,
        bytes: 4_000_000_000,
        onlyInVaultCount: 0,
        heldAt: '2026-11-24T02:05:00Z',
      },
    }),
  ]

  it('counts what needs attention: sign-in, failures and held deletions of photos or files', () => {
    expect(countByFilter(accounts)).toEqual({ all: 8, attention: 4, syncing: 2, disabled: 1 })
    expect(accounts.filter((a) => inFilter(a, 'attention')).map((a) => a.id)).toEqual([
      'b',
      'c',
      'g',
      'h',
    ])
  })

  it('searches the name, the Apple ID and the owner, ignoring case and accents', () => {
    const a = account({ name: 'Café photos' })
    expect(matchesQuery(a, 'cafe')).toBe(true)
    expect(matchesQuery(a, 'MING.WANG')).toBe(true)
    expect(matchesQuery(a, 'ming wang')).toBe(true)
    expect(matchesQuery(a, 'meiling')).toBe(false)
    expect(matchesQuery(a, '  ')).toBe(true)
  })
})

describe('dates as the account pages say them', () => {
  const now = new Date(2026, 10, 24, 10, 0)

  it('counts calendar days', () => {
    expect(daysUntil(new Date(2026, 11, 31, 23, 0), now)).toBe(37)
    expect(daysUntil(new Date(2026, 10, 24, 0, 1), now)).toBe(0)
    expect(daysUntil(new Date(2026, 10, 23, 23, 59), now)).toBe(-1)
    expect(formatInDays(38, 'en')).toBe('in 38 days')
    expect(formatInDays(1, 'en')).toBe('tomorrow')
    expect(formatInDays(38, 'zh-TW')).toBe(
      new Intl.RelativeTimeFormat('zh-TW', { numeric: 'auto' }).format(38, 'day'),
    )
  })

  it('says today, tomorrow and yesterday, then the date', () => {
    expect(formatComing(new Date(2026, 10, 25, 3, 0), 'en', now)).toBe('Tomorrow 03:00')
    expect(formatComing(new Date(2026, 10, 24, 23, 0), 'zh-TW', now)).toBe(
      zhText('Today {time}', { time: '23:00' }),
    )
    expect(formatComing(new Date(2026, 10, 28, 3, 0), 'en', now)).toBe('Nov 28, 03:00')
    expect(formatPast(new Date(2026, 10, 24, 3, 12), 'zh-TW', now)).toBe(
      zhText('Today {time}', { time: '03:12' }),
    )
    expect(formatPast(new Date(2026, 10, 23, 3, 0), 'en', now)).toBe('Yesterday 03:00')
    expect(formatPast(new Date(2026, 10, 21, 3, 0), 'zh-TW', now)).toBe(
      formatDateTime(new Date(2026, 10, 21, 3, 0), 'zh-TW', now),
    )
    // Another year: the date alone.
    expect(formatPast(new Date(2025, 2, 2, 3, 0), 'zh-TW', now)).toBe(
      formatDate(new Date(2025, 2, 2), 'zh-TW'),
    )
  })
})

describe('the sync in words', () => {
  it('measures the download and the runs', () => {
    expect(downloadPercent(progress)).toBe(62)
    expect(downloadPercent({ ...progress, stage: 'listing', total: null })).toBeNull()
    expect(downloadPercent({ ...progress, stage: 'previews' })).toBe(100)
    expect(runMinutes('2026-11-24T03:00:00Z', '2026-11-24T03:12:20Z')).toBe(12)
    expect(runMinutes('2026-11-24T03:00:00Z', '2026-11-24T03:00:10Z')).toBe(1)
    expect(runMinutes('2026-11-24T03:00:00Z', null)).toBeNull()
  })

  it('says the time left and how long a run took', () => {
    expect(timeLeftText(en, 70)).toBe('About 1 minute')
    expect(timeLeftText(en, 18 * 60)).toBe('About 18 minutes')
    expect(timeLeftText(en, 30)).toBe('Less than a minute')
    expect(timeLeftText(en, 3 * 3600)).toBe('About 3 hours')
    expect(timeLeftText(zh, 70)).toBe(zhText('About {count} minutes', { count: 1 }))
    expect(durationText(en, 12)).toBe('12 min')
    expect(durationText(zh, 65)).toBe(zhText('{h} h {m} min', { h: 1, m: 5 }))
  })

  it('says who started a run and how it ended', () => {
    expect(startedLine(en, progress, '10:05')).toBe('Manual, started 10:05 by Ming Wang')
    expect(startedLine(zh, progress, '10:05')).toBe(
      zhText('Manual, started {time} by {name}', { time: '10:05', name: 'Ming Wang' }),
    )
    const run: SyncRun = {
      id: 'r',
      kind: 'incremental',
      cause: 'schedule',
      status: 'succeeded',
      startedAt: '',
      finishedAt: null,
      startedBy: null,
      counts: { added: 41, updated: 2, leftIcloud: 0, failed: 2, files: null },
      error: null,
    }
    expect(runResult(en, run)).toEqual({ tone: 'warn', label: 'Partly failed' })
    expect(runResult(en, { ...run, counts: { ...run.counts, failed: 0 } }).tone).toBe('ok')
    expect(runResult(zh, { ...run, status: 'cancelled' }).label).toBe(zhText('Cancelled'))
  })

  it('describes the schedule', () => {
    const daily: Schedule = {
      enabled: true,
      everyMinutes: 1440,
      cron: null,
      windows: [{ start: '02:00', end: '06:00' }],
    }
    expect(scheduleText(en, daily)).toBe('Once a day, between 02:00 and 06:00')
    expect(scheduleText(zh, daily)).toBe(
      zhText('{frequency}, between {start} and {end}', {
        frequency: zhText('Once a day'),
        start: '02:00',
        end: '06:00',
      }),
    )
    expect(frequencyText(en, { ...daily, everyMinutes: 60 })).toBe('Every hour')
    expect(frequencyText(en, { ...daily, everyMinutes: 360 })).toBe('Every 6 hours')
    expect(frequencyText(en, { ...daily, everyMinutes: 45 })).toBe('Every 45 minutes')
    expect(frequencyText(en, { ...daily, cron: '0 3 * * 1' })).toBe(
      'On a custom schedule (0 3 * * 1)',
    )
    expect(scheduleText(en, { ...daily, enabled: false })).toBe('Only when started by hand')
  })

  it('gives the list its second line by state', () => {
    const coming = () => 'Tomorrow 03:00'
    expect(nextLine(en, account({ nextRunAt: 'x' }), coming)).toBe('Next: Tomorrow 03:00')
    expect(nextLine(en, account({ sync: progress, status: 'syncing' }), coming)).toBe(
      'Downloading 31 / 50',
    )
    expect(
      nextLine(zh, account({ sync: { ...progress, state: 'paused' }, status: 'syncing' }), coming),
    ).toBe(zhText('Paused at {done} / {total}', { done: '31', total: '50' }))
    expect(nextLine(en, account({ status: 'needs_reauth' }), coming)).toBe(
      'Resumes after signing in again',
    )
    expect(nextLine(zh, account({ status: 'disabled' }), coming)).toBe(zhText('Not scheduled'))
  })
})

describe("an account's folders moving", () => {
  const move = (state: string, cause = 'upgrade') => ({ folderMove: { state, cause } })

  it("doesn't offer a sync while they move or are stuck", () => {
    expect(foldersBusy({ folderMove: null })).toBe(false)
    expect(foldersBusy(move('waiting'))).toBe(false)
    expect(foldersBusy(move('moving'))).toBe(true)
    expect(foldersBusy(move('stuck'))).toBe(true)
    expect(foldersBusy(move('failed'))).toBe(false)
    expect(foldersBusy(move('done'))).toBe(false)
  })

  it('counts a waiting owner change as moving: it moves at once', () => {
    expect(foldersBusy(move('waiting', 'owner'))).toBe(true)
  })

  it('says how long a move took', () => {
    const t = i18n.getFixedT('en')
    expect(moveDurationText(t, 4200)).toBe('4 seconds')
    expect(moveDurationText(t, 300)).toBe('1 second')
    expect(moveDurationText(t, 125_000)).toBe('2 min')
  })
})
