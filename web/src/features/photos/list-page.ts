/**
 * The page of the album area that shows a list, from the list's parameters
 * (as the viewer gets them in `?in=`): an album, the shared library, a smart
 * album, or a search. The viewer goes there when it closes and has no page
 * to go back to.
 */
import type { SmartAlbumKind } from '@/api/types'

import { smartParams } from './smart-albums'

const smartKinds: readonly SmartAlbumKind[] = [
  'favorites',
  'videos',
  'live_photos',
  'selfies',
  'portraits',
  'screenshots',
  'panoramas',
  'slow_motion',
  'time_lapse',
  'bursts',
  'raw',
]

/** Parameters only search sets (with `album` in capture order, the search's album filter). */
const searchOnly = ['q', 'media', 'camera', 'place', 'hasLocation', 'annotationSource']

/** The day before a `YYYY-MM-DD` day (the inclusive "to" of an exclusive `until`). */
function dayBefore(text: string): string {
  const date = new Date(`${text}T00:00:00Z`)
  date.setUTCDate(date.getUTCDate() - 1)
  return date.toISOString().slice(0, 10)
}

/** The account filter's query for a list of one account, as the album pages take it. */
function accountQuery(accounts: string | undefined): string {
  return accounts && !accounts.includes(',') ? `?account=${encodeURIComponent(accounts)}` : ''
}

/** Every parameter the search page's lists can have. */
const searchNames = new Set([
  ...searchOnly,
  'from',
  'until',
  'accounts',
  'favorite',
  'inIcloud',
  'album',
  'order',
])

export function albumsListPage(params: Readonly<Record<string, string>>): string | null {
  const names = Object.keys(params)
  const rest = names.filter((name) => name !== 'accounts')
  const { album, library, accounts, order } = params
  if (album && rest.length === 1) return `/albums/${encodeURIComponent(album)}`
  if (library && rest.length === 1) return `/albums/shared/${encodeURIComponent(library)}`
  // A smart album: its own filter, and perhaps the account.
  const kind = smartKinds.find((k) => {
    const own = smartParams(k)
    return (
      rest.length === Object.keys(own).length &&
      Object.entries(own).every(([name, value]) => params[name] === value)
    )
  })
  if (kind) return `/albums/smart/${kind}${accountQuery(accounts)}`
  // A search: only the search page's parameters, and something besides the accounts.
  const search =
    rest.length > 0 &&
    names.every((name) => searchNames.has(name)) &&
    (order === undefined || (order === 'taken' && !!album))
  if (!search) return null
  // Back to the page with the same words and filters ("to" is inclusive there).
  const query = new URLSearchParams()
  for (const name of [...searchOnly, 'from', 'accounts', 'favorite', 'inIcloud', 'album']) {
    const value = params[name]
    if (value) query.set(name, value)
  }
  if (params.until) query.set('to', dayBefore(params.until))
  return `/search?${query.toString()}`
}
