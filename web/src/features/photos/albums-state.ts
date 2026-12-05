import type { LibraryCounts } from '@/api/types'

/**
 * What the albums page shows, from what exists: one empty state when there
 * is nothing at all yet, a line instead of an empty section when there are
 * no albums of one's own, else the albums.
 */
export type AlbumsPageState = 'no-accounts' | 'nothing-yet' | 'no-albums' | 'albums' | 'loading'

export interface AlbumsPageFacts {
  /** The accounts the user sees, once known. */
  accounts?: number
  /** Top-level albums and folders, once known. */
  albums?: number
  sharedLibraries?: number
  /** iCloud's shared albums (their items are not in the library's counts). */
  sharedAlbums?: number
  counts?: LibraryCounts
}

/** Nothing in the library, the hidden area or the trash. */
export function isEmptyLibrary(counts: LibraryCounts): boolean {
  return counts.library === 0 && (counts.hidden ?? 0) === 0 && counts.trash === 0
}

export function albumsPageState(facts: AlbumsPageFacts): AlbumsPageState {
  if (facts.accounts === 0) return 'no-accounts'
  if (facts.albums === undefined) return 'loading'
  if (facts.albums > 0) return 'albums'
  if (
    !facts.sharedLibraries &&
    !facts.sharedAlbums &&
    facts.counts &&
    isEmptyLibrary(facts.counts)
  ) {
    return 'nothing-yet'
  }
  return 'no-albums'
}
