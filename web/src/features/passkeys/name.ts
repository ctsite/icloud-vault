import { describeUserAgent } from '@/features/me/user-agent'

/** The device a system runs on, as people call it. Product names stay in English. */
function deviceName(system: string | null, device: string): string | null {
  switch (system) {
    case 'macOS':
      return 'Mac'
    case 'iOS':
      return 'iPhone'
    case 'iPadOS':
      return 'iPad'
    case 'Windows':
      return 'Windows'
    case 'ChromeOS':
      return 'Chromebook'
    case 'Linux':
      return 'Linux'
    case 'Android':
      return device === 'tablet' ? 'Android tablet' : 'Android phone'
    default:
      return null
  }
}

/**
 * A name to suggest for a new passkey, from the browser and system it is
 * made on: "Mac (Chrome)", "iPhone (Safari)". The person can change it.
 */
export function suggestPasskeyName(userAgent: string | null | undefined): string {
  const { browser, system, device } = describeUserAgent(userAgent)
  const on = deviceName(system, device)
  if (on && browser) return `${on} (${browser})`
  return on ?? browser ?? 'Passkey'
}
