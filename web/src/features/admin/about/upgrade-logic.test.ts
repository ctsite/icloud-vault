import { describe, expect, it } from 'vitest'

import {
  bytesOfTotal,
  formatDuration,
  localLogLine,
  shownStep,
  upgradeStatus,
} from './upgrade-logic'

import i18n from '@/i18n'

describe('the upgrade page', () => {
  it('shows the new version starting while the server is away', () => {
    expect(shownStep('stop', true)).toBe('start')
    expect(shownStep('backup', true)).toBe('start')
    expect(shownStep('download', true)).toBe('start')
    expect(shownStep('start', true)).toBe('start')
    expect(shownStep('verify', true)).toBe('verify')
    expect(shownStep('stop', false)).toBe('stop')
  })

  it('calls an unreachable server a restart', () => {
    expect(upgradeStatus('download', false)).toBe('downloading')
    expect(upgradeStatus('backup', false)).toBe('backing_up')
    expect(upgradeStatus('stop', true)).toBe('restarting')
    expect(upgradeStatus('backup', true)).toBe('restarting')
    expect(upgradeStatus('start', true)).toBe('restarting')
    expect(upgradeStatus('verify', false)).toBe('checking')
    // The server goes away only to restart, even when the last answer was still downloading.
    expect(upgradeStatus('download', true)).toBe('restarting')
  })

  it('writes durations in seconds, then minutes and seconds', () => {
    const en = i18n.getFixedT('en')
    expect(formatDuration(en, 38)).toBe('38 s')
    expect(formatDuration(en, 112)).toBe('1 min 52 s')
    // In Chinese the spacing rule puts the spaces in.
    expect(formatDuration(i18n.getFixedT('zh-TW'), 112)).toMatch(/^1 \S+ 52 \S+$/)
  })

  it('writes downloaded bytes in the unit of the total', () => {
    expect(bytesOfTotal(127_720_000, 206_000_000, 'en')).toBe('128 / 206 MB')
    expect(bytesOfTotal(0, 206_000_000, 'en')).toBe('0 / 206 MB')
    expect(bytesOfTotal(1_500_000_000, 2_100_000_000, 'en')).toBe('1.5 / 2.1 GB')
  })
})

describe('log lines', () => {
  it("shows the server's UTC time as the local time of day, and leaves other lines", () => {
    const line = '2026-11-24T08:12:03.123Z Backing up the database'
    const local = new Date('2026-11-24T08:12:03.123Z')
    const hh = String(local.getHours()).padStart(2, '0')
    expect(localLogLine(line, 'en')).toMatch(new RegExp(`^${hh}:12:03 Backing up the database$`))
    expect(localLogLine('no time here', 'en')).toBe('no time here')
  })
})
