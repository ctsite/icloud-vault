import { describe, expect, it } from 'vitest'

import { formatBytes, formatDateTime, formatDay, formatWhen } from './format'

const now = new Date(2026, 10, 23, 12, 0)

describe('format', () => {
  it('writes sizes with decimal units and three significant digits', () => {
    expect(formatBytes(486_000_000, 'en')).toBe('486 MB')
    expect(formatBytes(38_300_000_000, 'en')).toBe('38.3 GB')
    expect(formatBytes(1_060_000_000_000, 'zh-TW')).toBe('1.06 TB')
    expect(formatBytes(512, 'en')).toBe('512 B')
  })

  // Chinese characters are written as escapes (month \u6708, day \u65e5, year \u5e74).
  it('writes days the way each language does', () => {
    expect(formatDay(new Date(2026, 10, 21), 'zh-TW', now)).toBe('11\u670821\u65e5')
    expect(formatDay(new Date(2026, 10, 21), 'en', now)).toBe('Nov 21')
    expect(formatDay(new Date(2025, 2, 2), 'zh-TW', now)).toBe('2025\u5e743\u67082\u65e5')
    expect(formatDateTime(new Date(2026, 10, 21, 3, 0), 'zh-TW', now)).toBe(
      '11\u670821\u65e5 03:00',
    )
  })

  it('says when, relative to today', () => {
    expect(formatWhen(new Date(2026, 10, 23, 3, 12), 'en', now)).toBe('Today 03:12')
    expect(formatWhen(new Date(2026, 10, 22, 21, 15), 'en', now)).toBe('Yesterday 21:15')
    expect(formatWhen(new Date(2026, 10, 21, 3, 0), 'en', now)).toBe('2 days ago')
    expect(formatWhen(new Date(2026, 10, 1, 3, 0), 'en', now)).toBe('Nov 1')
  })
})
