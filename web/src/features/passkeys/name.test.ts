import { describe, expect, it } from 'vitest'

import { suggestPasskeyName } from './name'

describe('suggestPasskeyName', () => {
  it('names the device and the browser', () => {
    expect(
      suggestPasskeyName(
        'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36',
      ),
    ).toBe('Mac (Chrome)')
    expect(
      suggestPasskeyName(
        'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1',
      ),
    ).toBe('iPhone (Safari)')
    expect(
      suggestPasskeyName(
        'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0',
      ),
    ).toBe('Windows (Edge)')
    expect(
      suggestPasskeyName(
        'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36',
      ),
    ).toBe('Android phone (Chrome)')
  })

  it('falls back to what it knows', () => {
    expect(suggestPasskeyName('SomeBot/1.0')).toBe('Passkey')
    expect(suggestPasskeyName('')).toBe('Passkey')
    expect(suggestPasskeyName(null)).toBe('Passkey')
  })
})
