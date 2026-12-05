import { describe, expect, it } from 'vitest'

import { albumsPageState, isEmptyLibrary } from './albums-state'

import type { LibraryCounts } from '@/api/types'

const counts = (library: number, hidden: number | null = 0, trash = 0): LibraryCounts => ({
  library,
  hidden,
  trash,
  vaultOnly: 0,
  smart: {} as LibraryCounts['smart'],
})

describe('the albums page', () => {
  it('is one empty state without accounts, whatever else is known', () => {
    expect(albumsPageState({ accounts: 0 })).toBe('no-accounts')
    expect(albumsPageState({ accounts: 0, albums: 3 })).toBe('no-accounts')
  })

  it('waits for the albums before deciding', () => {
    expect(albumsPageState({ accounts: 2 })).toBe('loading')
    expect(albumsPageState({})).toBe('loading')
  })

  it('lists albums when there are any', () => {
    expect(albumsPageState({ accounts: 1, albums: 4, counts: counts(0) })).toBe('albums')
  })

  it('says there are no albums in a line when the library has photos', () => {
    expect(albumsPageState({ accounts: 1, albums: 0, counts: counts(120) })).toBe('no-albums')
    // Counts not known yet: no albums, and the rest of the page as it comes.
    expect(albumsPageState({ accounts: 1, albums: 0 })).toBe('no-albums')
    // A shared library is something to show.
    expect(albumsPageState({ accounts: 1, albums: 0, sharedLibraries: 1, counts: counts(0) })).toBe(
      'no-albums',
    )
    // So are shared albums: their items are not in the library's counts.
    expect(albumsPageState({ accounts: 1, albums: 0, sharedAlbums: 2, counts: counts(0) })).toBe(
      'no-albums',
    )
  })

  it('is one empty state when nothing has been synced at all', () => {
    expect(albumsPageState({ accounts: 1, albums: 0, counts: counts(0) })).toBe('nothing-yet')
  })

  it('counts the hidden photos and the trash as something', () => {
    expect(isEmptyLibrary(counts(0, null, 0))).toBe(true)
    expect(isEmptyLibrary(counts(0, 3, 0))).toBe(false)
    expect(isEmptyLibrary(counts(0, 0, 2))).toBe(false)
  })
})
