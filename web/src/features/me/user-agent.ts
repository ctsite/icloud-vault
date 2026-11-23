/**
 * What a browser's user agent says about it, for the list of signed-in
 * browsers: the browser's name, the system it runs on, and whether it is a
 * phone, a tablet or a computer. Names are product names and stay in English.
 *
 * The order of the checks matters: Edge, Opera, Samsung Internet and the iOS
 * builds of Chrome, Firefox and Edge also say "Chrome" or "Safari", and
 * Android also says "Linux", iOS "like Mac OS X". macOS and Windows froze
 * their version numbers in the user agent, so no system version is shown.
 */

export type DeviceKind = 'phone' | 'tablet' | 'computer' | 'unknown'

export interface BrowserInfo {
  /** "Chrome", "Safari", "Firefox"…; null when the user agent names no known browser. */
  browser: string | null
  /** "macOS", "Windows", "iOS", "iPadOS", "Android"…; null when unknown. */
  system: string | null
  device: DeviceKind
}

const browsers: [RegExp, string][] = [
  [/\bEdg(?:e|A|iOS)?\//, 'Edge'],
  [/\bOPR\/|\bOPiOS\/|\bOPT\/|\bOpera\b/, 'Opera'],
  [/\bSamsungBrowser\//, 'Samsung Internet'],
  [/\bVivaldi\//, 'Vivaldi'],
  [/\bYaBrowser\//, 'Yandex Browser'],
  [/\bFxiOS\//, 'Firefox'],
  [/\bCriOS\//, 'Chrome'],
  [/\bFirefox\//, 'Firefox'],
  [/\bHeadlessChrome\//, 'Chrome'],
  [/\bChromium\//, 'Chromium'],
  [/\bChrome\//, 'Chrome'],
  [/\bVersion\/[\d.]+.*\bSafari\//, 'Safari'],
]

function systemOf(ua: string): Pick<BrowserInfo, 'system' | 'device'> {
  if (/\biPhone\b|\biPod\b/.test(ua)) return { system: 'iOS', device: 'phone' }
  if (/\biPad\b/.test(ua)) return { system: 'iPadOS', device: 'tablet' }
  if (/\bAndroid\b/.test(ua)) {
    return { system: 'Android', device: /\bMobile\b/.test(ua) ? 'phone' : 'tablet' }
  }
  if (/\bCrOS\b/.test(ua)) return { system: 'ChromeOS', device: 'computer' }
  if (/\bWindows\b/.test(ua)) return { system: 'Windows', device: 'computer' }
  if (/\bMacintosh\b|\bMac OS X\b/.test(ua)) return { system: 'macOS', device: 'computer' }
  if (/\bLinux\b|\bX11\b/.test(ua)) return { system: 'Linux', device: 'computer' }
  return { system: null, device: 'unknown' }
}

/** Reads a user agent; any string (or none) gives an answer. */
export function describeUserAgent(userAgent: string | null | undefined): BrowserInfo {
  const ua = (userAgent ?? '').trim()
  if (!ua) return { browser: null, system: null, device: 'unknown' }
  const { system, device } = systemOf(ua)
  let browser = browsers.find(([pattern]) => pattern.test(ua))?.[1] ?? null
  // Apps on iPhone and iPad all use Safari's engine; a web app on the home
  // screen leaves out the "Safari" part.
  if (!browser && (system === 'iOS' || system === 'iPadOS') && /\bAppleWebKit\//.test(ua)) {
    browser = 'Safari'
  }
  return { browser, system, device }
}
