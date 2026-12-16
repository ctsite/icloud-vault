import { describe, expect, it } from 'vitest'

import {
  awaitingNote,
  daysAgo,
  daysSince,
  healthDetail,
  healthPause,
  healthShortTitle,
  healthTitle,
  healthTone,
  lastFullFigure,
  lastFullLine,
  lastFullNote,
  recentPercent,
  scopeText,
  turnedOff,
} from './text'

import type { BackupHealth } from '@/api/types'
import i18n from '@/i18n'
import zhTW from '@/i18n/locales/zh-TW.json'
import { fillPlaceholders } from '@/i18n/spacing'

const en = i18n.getFixedT('en')
const zh = i18n.getFixedT('zh-TW')

/** The Traditional Chinese for an English text, from the translation file. */
function zhText(english: string, vars: Record<string, string | number> = {}): string {
  const text = (zhTW as Record<string, string>)[english]
  if (text === undefined) throw new Error(`no Traditional Chinese for ${english}`)
  return fillPlaceholders(text, vars, 'zh-TW')
}

const now = new Date(2026, 11, 16, 14, 0)

function at(days: number, hours = 3): string {
  return new Date(2026, 11, 16 - days, hours).toISOString()
}

function health(change: Partial<BackupHealth> = {}): BackupHealth {
  return {
    state: 'ok',
    recheckDays: 30,
    files: 21_946,
    fullyConfirmedAt: at(6),
    recentlyConfirmed: 21_946,
    notRecentlyConfirmed: 0,
    sizeOnly: 214,
    awaitingDownload: 0,
    unrecoverable: 0,
    lastFoundAt: null,
    coversDriveFiles: false,
    ...change,
  }
}

describe('the days since the last full verification', () => {
  it('counts calendar days on the reader’s clock', () => {
    expect(daysSince(at(0, 1), now)).toBe(0)
    expect(daysSince(at(1, 23), now)).toBe(1)
    expect(daysSince(at(6), now)).toBe(6)
    // A clock a little behind the server's never says "in 1 day".
    expect(daysSince(new Date(2026, 11, 17, 1).toISOString(), now)).toBe(0)
  })

  it('says it as each language does', () => {
    expect(daysAgo(at(6), 'en', now)).toBe('6 days ago')
    expect(daysAgo(at(1), 'en', now)).toBe('yesterday')
    expect(daysAgo(at(0), 'en', now)).toBe('today')
    expect(daysAgo(at(6), 'zh-TW', now)).toBe(
      new Intl.RelativeTimeFormat('zh-TW', { numeric: 'auto' }).format(-6, 'day'),
    )
  })

  it('names the day itself for a turned-off account, whose date only grows older', () => {
    const off = health({ state: 'disabled', fullyConfirmedAt: new Date(2025, 2, 2).toISOString() })
    expect(lastFullFigure(off, true, 'en', now)).toBe('Mar 2, 2025')
    expect(lastFullFigure(health({ fullyConfirmedAt: null }), false, 'en', now)).toBe('—')
    expect(lastFullFigure(health(), false, 'en', now)).toBe('6 days ago')
  })
})

describe('the conclusion', () => {
  it('warns only for files that can no longer be retrieved', () => {
    expect(healthTone('lost')).toBe('warn')
    expect(healthTone('ok')).toBe('ok')
    expect(healthTone('checking')).toBe('sync')
    expect(healthTone('first_sync')).toBe('sync')
    expect(healthTone('disabled')).toBe('off')
  })

  it('reads in a few words', () => {
    expect(healthTitle(en, health())).toBe('Everything verified')
    expect(healthTitle(en, health({ state: 'lost', unrecoverable: 3 }))).toBe(
      '3 files can no longer be retrieved from iCloud',
    )
    expect(healthTitle(en, health({ state: 'lost', unrecoverable: 1 }))).toBe(
      '1 file can no longer be retrieved from iCloud',
    )
    expect(healthTitle(zh, health({ state: 'lost', unrecoverable: 3 }))).toBe(
      zhText('{n} files can no longer be retrieved from iCloud', { n: 3 }),
    )
    expect(healthTitle(zh, health({ state: 'first_sync' }))).toBe(
      zhText('First sync; downloads verified'),
    )
    expect(healthShortTitle(zh, health({ state: 'first_sync' }))).toBe(zhText('Downloads verified'))
    expect(healthShortTitle(zh, health())).toBe(zhText('Everything verified'))
  })

  it('pauses verifying while syncing is stopped, not while it waits on Apple', () => {
    expect(healthPause('needs_reauth', false)).toBe('sign_in')
    expect(healthPause('error', false)).toBe('failing')
    expect(healthPause('error', true)).toBeNull()
    expect(healthPause('ok', false)).toBeNull()
    const checking = health({ state: 'checking', notRecentlyConfirmed: 2_140 })
    expect(healthDetail(en, checking, null)).toBe(
      '2,140 files have not been verified for more than 30 days; the next sync continues with them. Everything verified so far is fine.',
    )
    expect(healthDetail(zh, checking, 'sign_in')).toBe(
      zhText(
        '{n} files have not been verified for more than {days} days; verification continues after signing in again. Everything verified so far is fine.',
        { n: '2,140', days: 30 },
      ),
    )
  })

  it('never rounds the share verified recently up to 100%', () => {
    expect(recentPercent(health({ recentlyConfirmed: 21_945, notRecentlyConfirmed: 1 }))).toBe(99)
    expect(recentPercent(health())).toBe(100)
    expect(recentPercent(health({ recentlyConfirmed: 0, notRecentlyConfirmed: 0 }))).toBeNull()
  })
})

describe('the notes', () => {
  it('says since when every file was verified, or how many are older', () => {
    expect(lastFullNote(en, health(), false, 'en', false, now)).toMatch(
      /^Every file verified again since /,
    )
    const behind = health({ state: 'checking', notRecentlyConfirmed: 1_286 })
    expect(lastFullNote(en, behind, false, 'en', true, now)).toBe(
      '1,286 not verified for over 30 days',
    )
    expect(
      lastFullNote(en, health({ state: 'first_sync', fullyConfirmedAt: null }), false, 'en', false),
    ).toBe('Not fully verified yet')
  })

  it('tells what the summary covers, with the files stored only here', () => {
    expect(scopeText(en, health(), false, 0)).toBe(
      'This summary covers the photos and videos of this account, 21,946 files. Shared Albums are on the Photos tab; Files (iCloud Drive) are not included.',
    )
    expect(scopeText(en, health(), false, 3_120)).toContain('3,120 of them are stored only here')
    expect(scopeText(en, health({ state: 'disabled' }), true, 3_120)).toContain(
      'it is only found once the account is turned on and verified again',
    )
  })

  it('keeps a turned-off account in the past tense when files can no longer be retrieved', () => {
    const lost = health({
      state: 'lost',
      unrecoverable: 2,
      awaitingDownload: 1,
      fullyConfirmedAt: new Date(2025, 2, 2).toISOString(),
    })
    expect(turnedOff(lost, 'disabled')).toBe(true)
    expect(turnedOff(lost, 'ok')).toBe(false)
    expect(lastFullFigure(lost, true, 'en', now)).toBe('Mar 2, 2025')
    expect(lastFullNote(en, lost, true, 'en', false, now)).toBe(
      'Every file was verified before it was turned off',
    )
    expect(awaitingNote(en, 1, true, false)).toBe(
      'Still in iCloud; downloaded again once the account is turned on',
    )
    expect(lastFullLine(en, lost, true, 'en')).toBe('Fully verified Mar 2, 2025')
    expect(scopeText(en, lost, true, 0)).toContain('it is only found once the account is turned on')
  })

  it('says when each account was last fully verified on the vault page', () => {
    expect(lastFullLine(en, health({ fullyConfirmedAt: null }), false, 'en')).toBe(
      'Not fully verified yet',
    )
    expect(lastFullLine(zh, health({ fullyConfirmedAt: null }), false, 'zh-TW')).toBe(
      zhText('Not fully verified yet'),
    )
  })
})
