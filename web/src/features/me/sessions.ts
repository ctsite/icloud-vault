import type { TFunction } from 'i18next'

import { describeUserAgent, type BrowserInfo } from './user-agent'

import type { SessionInfo } from '@/api/types'

/** "Chrome on macOS", or as much of it as the user agent tells. */
export function browserLabel(t: TFunction, info: BrowserInfo): string {
  if (info.browser && info.system) {
    return t('{browser} on {system}', { browser: info.browser, system: info.system })
  }
  // A product name: the same in every language.
  if (info.browser) return info.browser
  if (info.system) return t('A browser on {system}', { system: info.system })
  return t('Unknown browser')
}

/** A session with what its user agent says. */
export interface DescribedSession extends SessionInfo {
  info: BrowserInfo
}

/** This browser first, then the most recently used. */
export function orderSessions(items: readonly SessionInfo[]): DescribedSession[] {
  return items
    .map((session) => ({ ...session, info: describeUserAgent(session.userAgent) }))
    .sort(
      (a, b) =>
        Number(b.current) - Number(a.current) ||
        Date.parse(b.lastSeenAt) - Date.parse(a.lastSeenAt) ||
        Date.parse(b.createdAt) - Date.parse(a.createdAt),
    )
}

/** Whether a session was used so recently that it counts as in use now. */
export function activeNow(session: SessionInfo, now = Date.now()): boolean {
  return session.current || now - Date.parse(session.lastSeenAt) < 5 * 60_000
}
