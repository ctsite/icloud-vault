import { describe, expect, it } from 'vitest'

import { describeUserAgent } from './user-agent'

const agents = {
  chromeMac:
    'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36',
  headlessChrome:
    'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/131.0.0.0 Safari/537.36',
  safariMac:
    'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15',
  edgeWindows:
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0',
  firefoxWindows:
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:132.0) Gecko/20100101 Firefox/132.0',
  firefoxLinux: 'Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0',
  operaWindows:
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 OPR/115.0.0.0',
  chromeOs:
    'Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36',
  safariIphone:
    'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1',
  homeScreenIphone:
    'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148',
  chromeIphone:
    'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/131.0.6778.73 Mobile/15E148 Safari/604.1',
  firefoxIphone:
    'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) FxiOS/132.0 Mobile/15E148 Safari/605.1.15',
  edgeIphone:
    'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 EdgiOS/131.2903.68 Mobile/15E148 Safari/605.1.15',
  safariIpad:
    'Mozilla/5.0 (iPad; CPU OS 17_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.7 Mobile/15E148 Safari/604.1',
  chromeAndroidPhone:
    'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36',
  chromeAndroidTablet:
    'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36',
  samsungAndroid:
    'Mozilla/5.0 (Linux; Android 14; SAMSUNG SM-S921B) AppleWebKit/537.36 (KHTML, like Gecko) SamsungBrowser/26.0 Chrome/122.0.0.0 Mobile Safari/537.36',
  edgeAndroid:
    'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36 EdgA/131.0.0.0',
  firefoxAndroid: 'Mozilla/5.0 (Android 14; Mobile; rv:132.0) Gecko/132.0 Firefox/132.0',
} as const

describe('describeUserAgent', () => {
  it.each([
    ['chromeMac', 'Chrome', 'macOS', 'computer'],
    ['headlessChrome', 'Chrome', 'macOS', 'computer'],
    ['safariMac', 'Safari', 'macOS', 'computer'],
    ['edgeWindows', 'Edge', 'Windows', 'computer'],
    ['firefoxWindows', 'Firefox', 'Windows', 'computer'],
    ['firefoxLinux', 'Firefox', 'Linux', 'computer'],
    ['operaWindows', 'Opera', 'Windows', 'computer'],
    ['chromeOs', 'Chrome', 'ChromeOS', 'computer'],
    ['safariIphone', 'Safari', 'iOS', 'phone'],
    ['homeScreenIphone', 'Safari', 'iOS', 'phone'],
    ['chromeIphone', 'Chrome', 'iOS', 'phone'],
    ['firefoxIphone', 'Firefox', 'iOS', 'phone'],
    ['edgeIphone', 'Edge', 'iOS', 'phone'],
    ['safariIpad', 'Safari', 'iPadOS', 'tablet'],
    ['chromeAndroidPhone', 'Chrome', 'Android', 'phone'],
    ['chromeAndroidTablet', 'Chrome', 'Android', 'tablet'],
    ['samsungAndroid', 'Samsung Internet', 'Android', 'phone'],
    ['edgeAndroid', 'Edge', 'Android', 'phone'],
    ['firefoxAndroid', 'Firefox', 'Android', 'phone'],
  ] as const)('reads %s', (name, browser, system, device) => {
    expect(describeUserAgent(agents[name])).toEqual({ browser, system, device })
  })

  it('knows nothing without a user agent', () => {
    const nothing = { browser: null, system: null, device: 'unknown' }
    expect(describeUserAgent(null)).toEqual(nothing)
    expect(describeUserAgent(undefined)).toEqual(nothing)
    expect(describeUserAgent('')).toEqual(nothing)
    expect(describeUserAgent('   ')).toEqual(nothing)
  })

  it('names no browser for programs that are not browsers', () => {
    expect(describeUserAgent('curl/8.7.1')).toEqual({
      browser: null,
      system: null,
      device: 'unknown',
    })
    expect(describeUserAgent('python-requests/2.32.3')).toMatchObject({ browser: null })
    expect(describeUserAgent('Mozilla/5.0 (Windows NT 10.0; Win64; x64)')).toEqual({
      browser: null,
      system: 'Windows',
      device: 'computer',
    })
  })

  it('reads what is left of a user agent cut short', () => {
    // The server keeps the first 256 characters.
    expect(describeUserAgent(agents.edgeAndroid.slice(0, 40))).toEqual({
      browser: null,
      system: 'Android',
      device: 'tablet',
    })
    expect(describeUserAgent(`${agents.chromeMac}${' extra'.repeat(60)}`.slice(0, 256))).toEqual({
      browser: 'Chrome',
      system: 'macOS',
      device: 'computer',
    })
  })
})
