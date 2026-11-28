import { describe, expect, it } from 'vitest'

import type { PlaceName } from '@/api/types'

import { placeText } from './place'

// Taipei City's Xinyi District.
const xinyi: PlaceName = {
  short: { en: 'Xinyi District, Taipei City', zhHant: '\u81fa\u5317\u5e02\u4fe1\u7fa9\u5340' },
  full: {
    en: 'Xinyi District, Taipei City, Taiwan',
    zhHant: '\u81fa\u7063\u81fa\u5317\u5e02\u4fe1\u7fa9\u5340',
  },
  country: 'TW',
}

describe('placeText', () => {
  it('names a place in the language shown', () => {
    expect(placeText(xinyi, 'short', 'en')).toBe('Xinyi District, Taipei City')
    expect(placeText(xinyi, 'full', 'en')).toBe('Xinyi District, Taipei City, Taiwan')
    expect(placeText(xinyi, 'short', 'zh-TW')).toBe('\u81fa\u5317\u5e02\u4fe1\u7fa9\u5340')
    expect(placeText(xinyi, 'full', 'zh-TW')).toBe(
      '\u81fa\u7063\u81fa\u5317\u5e02\u4fe1\u7fa9\u5340',
    )
  })

  it('has nothing to say without a place', () => {
    expect(placeText(null)).toBeNull()
    expect(placeText(undefined, 'full', 'zh-TW')).toBeNull()
  })
})
