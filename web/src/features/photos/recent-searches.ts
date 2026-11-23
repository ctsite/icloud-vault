/**
 * Recent searches, kept by this browser for each user (docs/api/albums.md,
 * "Recent searches"): the last eight, as the search page's query, newest
 * first. Storage may be unavailable or hold anything; reading never fails.
 */
import { readSearch, writeSearch, type SearchState } from './search-state'

const limit = 8
const prefix = 'icloud-vault.recent-searches.'

export interface RecentSearch {
  /** The search page's query (`q=beach&favorite=true`). */
  query: string
  /** When it was made (ms). */
  at: number
}

function key(userId: string): string {
  return `${prefix}${userId}`
}

export function recentSearches(userId: string): RecentSearch[] {
  try {
    const saved: unknown = JSON.parse(window.localStorage.getItem(key(userId)) ?? '[]')
    if (!Array.isArray(saved)) return []
    return saved
      .filter(
        (entry): entry is RecentSearch =>
          typeof entry === 'object' &&
          entry !== null &&
          typeof (entry as RecentSearch).query === 'string' &&
          typeof (entry as RecentSearch).at === 'number',
      )
      .map((entry) => ({
        query: writeSearch(readSearch(new URLSearchParams(entry.query))).toString(),
        at: entry.at,
      }))
      .filter((entry) => entry.query !== '')
      .slice(0, limit)
  } catch {
    return []
  }
}

/** Remembers a search (moving it to the top when it was there already). */
export function rememberSearch(userId: string, state: SearchState, now = Date.now()): void {
  const query = writeSearch(state).toString()
  if (!query) return
  const next = [{ query, at: now }, ...recentSearches(userId).filter((e) => e.query !== query)]
  try {
    window.localStorage.setItem(key(userId), JSON.stringify(next.slice(0, limit)))
  } catch {
    // Storage may be full or turned off; the search works without it.
  }
}

export function forgetSearches(userId: string): void {
  try {
    window.localStorage.removeItem(key(userId))
  } catch {
    // Nothing to forget.
  }
}
