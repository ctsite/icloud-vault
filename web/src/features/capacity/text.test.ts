import { describe, expect, it } from 'vitest'

import {
  accountLine,
  barLabel,
  diskEstimate,
  diskName,
  freePercent,
  growthText,
  lastsFor,
  segments,
  shortOfShare,
  sparkline,
  stateTone,
  vaultDiskState,
  vaultEstimate,
  whatYouCanDo,
} from './text'

import type { StorageDisk, StorageForecast, VaultDisk } from '@/api/types'
import i18n from '@/i18n'
import zhTW from '@/i18n/locales/zh-TW.json'
import { fillPlaceholders } from '@/i18n/spacing'

const en = i18n.getFixedT('en')
const zh = i18n.getFixedT('zh-TW')

/** The Traditional Chinese of an English text, filled in (as the page shows it). */
function zhText(english: string, vars: Record<string, string | number> = {}): string {
  const text = (zhTW as Record<string, string>)[english]
  if (text === undefined) throw new Error(`no translation for ${english}`)
  return fillPlaceholders(text, vars, 'zh-TW')
}

const GB = 1_000_000_000

function forecast(days: number | null, more: Partial<StorageForecast> = {}): StorageForecast {
  return {
    state: days === null ? 'insufficient' : 'estimate',
    days,
    daysUntilEstimate: days === null ? 4 : null,
    dailyBytes: days === null ? null : 1_760_000_000,
    basisDays: days === null ? 3 : 30,
    ...more,
  }
}

function disk(more: Partial<StorageDisk> = {}): StorageDisk {
  return {
    paths: [
      { path: '/icloud', role: 'root' },
      { path: '/cache', role: 'cache' },
    ],
    totalBytes: 1820 * GB,
    freeBytes: 384 * GB,
    usedBytes: 1436 * GB,
    photosBytes: 1064 * GB,
    sharedAlbumsBytes: 24 * GB,
    filesBytes: 86 * GB,
    cacheBytes: 42 * GB,
    otherBytes: 220 * GB,
    trashBytes: 1_200_000_000,
    forecast: forecast(218),
    state: 'ok',
    fullAccounts: [],
    accounts: [],
    ...more,
  }
}

describe('how long a disk lasts', () => {
  it('says days under 60, whole months up to a year, then more than a year', () => {
    expect(lastsFor(en, 0)).toBe('Within a day')
    expect(lastsFor(en, 1)).toBe('About 1 day')
    expect(lastsFor(en, 59)).toBe('About 59 days')
    expect(lastsFor(en, 60)).toBe('About 2 months')
    expect(lastsFor(en, 218)).toBe('About 7 months')
    expect(lastsFor(en, 365)).toBe('About 12 months')
    expect(lastsFor(en, 366)).toBe('More than a year')
    expect(lastsFor(zh, 25)).toBe(zhText('About {n} days', { n: 25 }))
    expect(lastsFor(zh, 218)).toBe(zhText('About {n} months', { n: 7 }))
    expect(lastsFor(zh, 500)).toBe(zhText('More than a year'))
  })

  it('rounds the share free down, as the server does', () => {
    expect(freePercent({ totalBytes: 1820 * GB, freeBytes: 73 * GB })).toBe(4)
    expect(shortOfShare({ totalBytes: 1000, freeBytes: 49 })).toBe(true)
    expect(shortOfShare({ totalBytes: 1000, freeBytes: 50 })).toBe(false)
    expect(freePercent({ totalBytes: 0, freeBytes: 0 })).toBeNull()
  })
})

describe('the estimate', () => {
  it('is plain with time to spare, a warning under 30 days or 5% free, danger once full', () => {
    expect(diskEstimate(en, disk())).toMatchObject({
      label: 'At this pace, it lasts',
      figure: 'About 7 months',
      note: 'Based on the last 30 days: 1.76 GB more a day on average',
      tone: null,
    })
    expect(diskEstimate(zh, disk()).note).toBe(
      zhText('Based on the last {n} days: {size} more a day on average', {
        n: 30,
        size: '1.76 GB',
      }),
    )
    expect(diskEstimate(en, disk({ forecast: forecast(25), state: 'low' })).tone).toBe('warn')
    expect(
      diskEstimate(en, disk({ freeBytes: 73 * GB, forecast: forecast(41), state: 'low' })).tone,
    ).toBe('warn')
    expect(
      diskEstimate(
        en,
        disk({
          freeBytes: 2_100_000_000,
          state: 'full',
          fullAccounts: [{ id: 'a_dad', name: "Dad's iCloud" }],
        }),
      ),
    ).toMatchObject({
      label: 'Free space',
      figure: 'Only 2.1 GB left',
      note: "Dad's iCloud stopped syncing because of it",
      tone: 'err',
    })
    const two = [
      { id: 'a_dad', name: "Dad's iCloud" },
      { id: 'a_mum', name: "Mum's iCloud" },
    ]
    expect(diskEstimate(en, disk({ state: 'full', fullAccounts: two })).note).toBe(
      '2 accounts stopped syncing because of it',
    )
  })

  it('shows the free space without an estimate', () => {
    expect(diskEstimate(en, disk({ forecast: forecast(null) }))).toMatchObject({
      label: 'Free space',
      figure: '384 GB',
      note: 'An estimate will be ready in 4 days',
      tone: null,
    })
    expect(diskEstimate(zh, disk({ forecast: forecast(null) })).note).toBe(
      zhText('An estimate will be ready in {n} days', { n: 4 }),
    )
    const flat = forecast(null, { state: 'no_growth', daysUntilEstimate: null, dailyBytes: -1 })
    expect(diskEstimate(en, disk({ forecast: flat })).note).toBe('No growth in the last 30 days')
    // Under 5% free, still a warning.
    expect(diskEstimate(en, disk({ freeBytes: 73 * GB, forecast: flat, state: 'low' })).tone).toBe(
      'warn',
    )
  })
})

describe('the vault page’s disk', () => {
  function vaultDisk(more: Partial<VaultDisk> = {}): VaultDisk {
    return {
      paths: ['/icloud'],
      freeBytes: 384 * GB,
      forecast: forecast(218),
      accounts: [],
      ...more,
    }
  }

  it('takes the server’s state: almost full by the share free too, full in danger', () => {
    // 4% free lasting 41 days: almost full, as the owner's notice says, without the share.
    const low = vaultDisk({ freeBytes: 73 * GB, forecast: forecast(41), state: 'low' })
    expect(vaultDiskState(low)).toBe('low')
    expect(stateTone(vaultDiskState(low))).toBe('warn')
    expect(vaultEstimate(en, low)).toMatchObject({ figure: 'About 41 days', tone: 'warn' })
    // Without an estimate, the free space in the warning colour.
    const flat = forecast(null, { state: 'no_growth', daysUntilEstimate: null, dailyBytes: 0 })
    expect(vaultEstimate(en, vaultDisk({ forecast: flat, state: 'low' }))).toMatchObject({
      figure: '384 GB',
      tone: 'warn',
    })
    expect(stateTone(vaultDiskState(vaultDisk({ forecast: forecast(5), state: 'urgent' })))).toBe(
      'warn',
    )
    // Full: what is left, in danger, without whose sync it stopped.
    const full = vaultDisk({ freeBytes: 1_800_000_000, forecast: forecast(1), state: 'full' })
    expect(stateTone(vaultDiskState(full))).toBe('err')
    expect(vaultEstimate(en, full)).toEqual({
      label: 'Free space',
      figure: 'Only 1.8 GB left',
      note: null,
      tone: 'err',
    })
    expect(vaultEstimate(en, vaultDisk({ state: 'ok' }))).toMatchObject({
      figure: 'About 7 months',
      tone: null,
    })
  })

  it('from a server before the state, is almost full under 30 days only', () => {
    expect(vaultDiskState(vaultDisk())).toBe('ok')
    expect(vaultDiskState(vaultDisk({ forecast: forecast(30) }))).toBe('ok')
    expect(vaultDiskState(vaultDisk({ forecast: forecast(29) }))).toBe('low')
    expect(vaultDiskState(vaultDisk({ forecast: forecast(6) }))).toBe('urgent')
    expect(vaultDiskState(vaultDisk({ forecast: forecast(null), freeBytes: GB }))).toBe('ok')
    expect(vaultEstimate(en, vaultDisk({ forecast: forecast(25) })).tone).toBe('warn')
  })
})

describe('what can be done', () => {
  it('only when almost full, with the reason first when it would not be plain', () => {
    const all =
      'What you can do: empty the trash ({size}), move thumbnails and previews to another disk, or use a larger disk.'
    expect(whatYouCanDo(en, disk())).toBeNull()
    expect(whatYouCanDo(en, disk({ forecast: forecast(25), state: 'low' }))).toBe(
      all.replace('{size}', '1.2 GB'),
    )
    expect(whatYouCanDo(en, disk({ forecast: forecast(5), state: 'urgent' }))).toBe(
      `Once it is full, new photos cannot be backed up. ${all.replace('{size}', '1.2 GB')}`,
    )
    expect(
      whatYouCanDo(en, disk({ freeBytes: 73 * GB, forecast: forecast(41), state: 'low' })),
    ).toMatch(/^Only 4% of the disk is free\. What you can do: /)
    // In Chinese the second sentence follows the first without a space.
    expect(whatYouCanDo(zh, disk({ forecast: forecast(5), state: 'urgent' }))).toBe(
      zhText('Once it is full, new photos cannot be backed up.') + zhText(all, { size: '1.2 GB' }),
    )
  })

  it('leaves out what does not apply', () => {
    const low = { forecast: forecast(25), state: 'low' as const }
    expect(whatYouCanDo(en, disk({ ...low, trashBytes: 0 }))).toBe(
      'What you can do: move thumbnails and previews to another disk, or use a larger disk.',
    )
    expect(whatYouCanDo(en, disk({ ...low, trashBytes: 0, cacheBytes: 0 }))).toBe(
      'What you can do: use a larger disk.',
    )
  })
})

describe('the bar and the accounts', () => {
  it('leaves out empty parts and keeps a sliver of a small one', () => {
    const parts = segments(
      [
        ['photos', 50],
        ['shared', 0],
        ['files', 1],
      ],
      1000,
    )
    expect(parts.map((p) => [p.kind, p.width])).toEqual([
      ['photos', 5],
      ['files', 0.4],
    ])
    expect(segments([['photos', 1]], 0)).toEqual([])
  })

  it('reads the bar out, with the free space last', () => {
    const parts = segments(
      [
        ['photos', 1060 * GB],
        ['other', 242 * GB],
      ],
      1820 * GB,
    )
    expect(barLabel(en, parts, 384 * GB)).toBe(
      'Photos and videos 1.06 TB, Other data 242 GB, Free space 384 GB',
    )
  })

  it('names an account’s kinds, each kept on one line, without files it does not see', () => {
    const line = accountLine(en, {
      photosBytes: 412 * GB,
      sharedAlbumsBytes: 14 * GB,
      filesBytes: 86 * GB,
    })
    expect(line).toBe(
      'Photos\u00a0412\u00a0GB, Shared\u00a0albums\u00a014\u00a0GB, Files\u00a086\u00a0GB',
    )
    expect(accountLine(en, { photosBytes: 38 * GB, sharedAlbumsBytes: 0, filesBytes: null })).toBe(
      'Photos\u00a038\u00a0GB',
    )
  })

  it('names a disk by its paths, or as another disk when none is shown', () => {
    expect(diskName(en, ['/icloud', '/cache'])).toBe('The disk of /icloud, /cache')
    expect(diskName(zh, ['/icloud', '/cache'])).toBe(
      zhText('The disk of {paths}', {
        paths: zhText('{counts}, {count}', { counts: '/icloud', count: '/cache' }),
      }),
    )
    expect(diskName(en, [])).toBe('Another disk')
  })

  it('says the growth over 30 days', () => {
    expect(growthText(en, 9_200_000_000)).toBe('+9.2 GB')
    expect(growthText(en, 0)).toBe('No growth')
    expect(growthText(en, -3 * GB)).toBe('−3 GB')
  })
})

describe('the sparkline', () => {
  it('fits the line in the box, with the last point at the end', () => {
    const spark = sparkline([0, 5, 10], 132, 28)
    // Moved to the first point, then lines to the others.
    expect(spark?.d.startsWith('M')).toBe(true)
    expect(spark?.d.slice(1).split('L')).toEqual(['3 24', '66 14', '129 4'])
    expect(spark).toMatchObject({ x: 129, y: 4 })
  })

  it('lays a line that does not move along the bottom, and draws nothing without days', () => {
    expect(sparkline([0, 0, 0], 88, 24)?.d.slice(1).split('L')).toEqual(['3 20', '44 20', '85 20'])
    expect(sparkline([7], 88, 24)).toMatchObject({ x: 3, y: 20 })
    expect(sparkline([], 88, 24)).toBeNull()
  })
})
