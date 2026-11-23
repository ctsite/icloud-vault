import { describe, expect, it } from 'vitest'

import { notificationKinds } from './notification-kinds'
import { activeNow, browserLabel, orderSessions } from './sessions'

import type { SessionInfo } from '@/api/types'
import i18n from '@/i18n'

const en = i18n.getFixedT('en')
const zh = i18n.getFixedT('zh-TW')

function session(partial: Partial<SessionInfo> & Pick<SessionInfo, 'id'>): SessionInfo {
  return {
    current: false,
    createdAt: '2026-11-20T01:00:00Z',
    lastSeenAt: '2026-11-23T01:00:00Z',
    expiresAt: '2026-11-30T01:00:00Z',
    ip: null,
    userAgent: null,
    ...partial,
  }
}

describe('browserLabel', () => {
  it('says the browser and the system, in either language', () => {
    const info = { browser: 'Chrome', system: 'macOS', device: 'computer' } as const
    expect(browserLabel(en, info)).toBe('Chrome on macOS')
    // The system first in Chinese, with a space beside each Latin name.
    expect(browserLabel(zh, info)).toMatch(/^macOS \S+ Chrome$/)
  })

  it('says as much as it knows', () => {
    expect(browserLabel(en, { browser: 'Firefox', system: null, device: 'unknown' })).toBe(
      'Firefox',
    )
    expect(browserLabel(en, { browser: null, system: 'Windows', device: 'computer' })).toBe(
      'A browser on Windows',
    )
    expect(browserLabel(en, { browser: null, system: null, device: 'unknown' })).toBe(
      'Unknown browser',
    )
  })
})

describe('orderSessions', () => {
  it('puts this browser first, then the most recently used', () => {
    const ordered = orderSessions([
      session({ id: '9', lastSeenAt: '2026-11-22T01:00:00Z' }),
      session({ id: '8', lastSeenAt: '2026-11-24T01:00:00Z' }),
      session({ id: '3', current: true, lastSeenAt: '2026-11-21T01:00:00Z' }),
      session({ id: '5', lastSeenAt: '2026-11-22T01:00:00Z', createdAt: '2026-11-21T01:00:00Z' }),
    ])
    expect(ordered.map((s) => s.id)).toEqual(['3', '8', '5', '9'])
  })

  it('reads each user agent', () => {
    const [first] = orderSessions([
      session({
        id: '1',
        userAgent:
          'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1',
      }),
    ])
    expect(first?.info).toEqual({ browser: 'Safari', system: 'iOS', device: 'phone' })
  })
})

describe('activeNow', () => {
  const now = Date.parse('2026-11-24T02:00:00Z')
  it('counts this browser and one used in the last minutes', () => {
    expect(activeNow(session({ id: '1', current: true }), now)).toBe(true)
    expect(activeNow(session({ id: '2', lastSeenAt: '2026-11-24T01:57:00Z' }), now)).toBe(true)
    expect(activeNow(session({ id: '3', lastSeenAt: '2026-11-24T01:50:00Z' }), now)).toBe(false)
  })
})

describe('notificationKinds', () => {
  it('offers system notices to administrators only', () => {
    expect(notificationKinds('user')).toEqual(['accountProblems', 'syncReports'])
    expect(notificationKinds('admin')).toEqual(['accountProblems', 'syncReports', 'system'])
    expect(notificationKinds('super_admin')).toEqual(['accountProblems', 'syncReports', 'system'])
  })
})
