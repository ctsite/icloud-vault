import { describe, expect, it } from 'vitest'

import {
  isWholeMonths,
  lastDayOfMonth,
  monthRange,
  monthsBetween,
  presetOf,
  presetRange,
  rangeText,
} from './search-dates'

const words = {
  both: (from: string, to: string) => `${from} – ${to}`,
  from: (from: string) => `from ${from}`,
  until: (to: string) => `until ${to}`,
}

describe('search dates', () => {
  it('knows the last day of every month, leap years and December included', () => {
    expect(lastDayOfMonth('2025-01')).toBe('2025-01-31')
    expect(lastDayOfMonth('2025-02')).toBe('2025-02-28')
    expect(lastDayOfMonth('2024-02')).toBe('2024-02-29')
    expect(lastDayOfMonth('2025-04')).toBe('2025-04-30')
    expect(lastDayOfMonth('2025-12')).toBe('2025-12-31')
  })

  it('turns months into days, in either order', () => {
    expect(monthRange('2025-06', '2026-11')).toEqual({ from: '2025-06-01', to: '2026-11-30' })
    expect(monthRange('2026-11', '2025-06')).toEqual({ from: '2025-06-01', to: '2026-11-30' })
    expect(monthRange('2025-12', '2025-12')).toEqual({ from: '2025-12-01', to: '2025-12-31' })
  })

  it('lists the months between two, across years', () => {
    expect(monthsBetween('2025-11', '2026-02')).toEqual([
      '2025-11',
      '2025-12',
      '2026-01',
      '2026-02',
    ])
    expect(monthsBetween('2026-02', '2026-02')).toEqual(['2026-02'])
    expect(monthsBetween('2026-03', '2026-02')).toEqual([])
  })

  it('has presets as of the browser’s day', () => {
    const now = new Date(2026, 10, 27, 15, 0)
    expect(presetRange('last30', now)).toEqual({ from: '2026-10-29', to: '2026-11-27' })
    expect(presetRange('thisYear', now)).toEqual({ from: '2026-01-01', to: '2026-12-31' })
    expect(presetRange('lastYear', now)).toEqual({ from: '2025-01-01', to: '2025-12-31' })
    expect(presetOf({ from: '2025-01-01', to: '2025-12-31' }, now)).toBe('lastYear')
    expect(presetOf({ from: '2025-01-02', to: '2025-12-31' }, now)).toBeNull()
  })

  it('writes whole months as months and other ranges as days', () => {
    expect(isWholeMonths({ from: '2025-06-01', to: '2026-11-30' })).toBe(true)
    expect(isWholeMonths({ from: '2025-06-14', to: '2026-11-30' })).toBe(false)
    expect(rangeText({ from: '2025-06-01', to: '2026-11-30' }, 'en-US', words)).toBe(
      'June 2025 – November 2026',
    )
    expect(rangeText({ from: '2025-06-01', to: '' }, 'de-DE', words)).toBe('from Juni 2025')
    expect(rangeText({ from: '2025-06-14', to: '2025-06-20' }, 'en-US', words)).toBe(
      '06/14/2025 – 06/20/2025',
    )
    expect(rangeText({ from: '2025-06-01', to: '2025-06-30' }, 'en-US', words)).toBe('June 2025')
    expect(rangeText({ from: '', to: '' }, 'en-US', words)).toBeNull()
  })
})
