import { describe, expect, it } from 'vitest'

import { sourceKey } from '@/features/library/list-source'

import {
  emptySearch,
  filterCount,
  isSearching,
  libraryFilters,
  nextDay,
  readSearch,
  searchSource,
  sharedAlbumSearch,
  sharedSource,
  withoutLibraryFilters,
  writeSearch,
} from './search-state'

describe('the search in the address', () => {
  it('reads what it writes', () => {
    const state = {
      ...emptySearch,
      q: 'beach',
      from: '2025-06-01',
      to: '2026-11-23',
      media: ['video' as const, 'photo' as const],
      accounts: ['a_meiling', 'a_ming'],
      favorite: true,
      location: 'with' as const,
      place: 'Taipei',
      storage: 'vault' as const,
      camera: 'iPhone 15 Pro',
      album: 'al_1',
      source: 'scene-tags',
      person: 'p_7',
    }
    const written = writeSearch(state)
    expect(readSearch(written)).toEqual({ ...state, media: ['photo', 'video'] })
    expect(written.get('media')).toBe('photo,video')
    // A person is a filter of the list, and only photos have one.
    expect(searchSource(state).params.person).toBe('p_7')
    expect(filterCount({ ...emptySearch, person: 'p_7' })).toBe(1)
  })

  it('leaves out what is not set, and ignores what it does not know', () => {
    expect(writeSearch(emptySearch).toString()).toBe('')
    expect(isSearching(emptySearch)).toBe(false)
    const odd = readSearch(
      new URLSearchParams('from=yesterday&media=photo,gif&hasLocation=maybe&inIcloud=x'),
    )
    expect(odd).toEqual({ ...emptySearch, media: ['photo'] })
  })

  it('drops the place when looking for items without a location', () => {
    const state = { ...emptySearch, location: 'without' as const, place: 'Taipei' }
    expect(writeSearch(state).has('place')).toBe(false)
    expect(searchSource(state).params.place).toBeUndefined()
    expect(searchSource(state).params.hasLocation).toBe('false')
  })

  it('counts the filters, not the words', () => {
    expect(filterCount({ ...emptySearch, q: 'cat' })).toBe(0)
    expect(filterCount({ ...emptySearch, from: '2025-01-01', to: '2025-02-01' })).toBe(1)
    expect(filterCount({ ...emptySearch, to: '2025-02-01' })).toBe(0)
    expect(filterCount({ ...emptySearch, favorite: true, storage: 'icloud' })).toBe(2)
  })
})

describe('the list a search reads', () => {
  it('ends the day after the inclusive "to"', () => {
    expect(nextDay('2026-11-23')).toBe('2026-11-24')
    expect(nextDay('2024-02-28')).toBe('2024-02-29')
    expect(nextDay('2025-12-31')).toBe('2026-01-01')
    const source = searchSource({ ...emptySearch, from: '2025-06-01', to: '2025-06-30' })
    expect(source.params).toEqual({ from: '2025-06-01', until: '2025-07-01' })
  })

  it('keeps an album filter in capture order', () => {
    expect(searchSource({ ...emptySearch, album: 'al_1' }).params).toEqual({
      album: 'al_1',
      order: 'taken',
    })
  })

  it('names the same list the same way, whatever the order things were chosen in', () => {
    const a = searchSource({ ...emptySearch, accounts: ['b', 'a'], media: ['video', 'photo'] })
    const b = searchSource({ ...emptySearch, accounts: ['a', 'b'], media: ['photo', 'video'] })
    expect(sourceKey(a)).toBe(sourceKey(b))
    expect(a.params).toEqual({ accounts: 'a,b', media: 'photo,video' })
  })

  it('turns the storage and location choices into the list filters', () => {
    expect(searchSource({ ...emptySearch, storage: 'vault' }).params).toEqual({
      inIcloud: 'false',
    })
    expect(searchSource({ ...emptySearch, storage: 'icloud', location: 'with' }).params).toEqual({
      inIcloud: 'true',
      hasLocation: 'true',
    })
    expect(searchSource({ ...emptySearch, favorite: true, q: '  cat ' }).params).toEqual({
      favorite: 'true',
      q: 'cat',
    })
  })
})

describe("the shared albums' part of a search", () => {
  const searched = {
    ...emptySearch,
    q: ' birthday ',
    from: '2026-01-01',
    to: '2026-02-28',
    media: ['video' as const, 'photo' as const],
    accounts: ['a_ming'],
    storage: 'icloud' as const,
  }

  it('reads shared albums with the words, dates, types, accounts and storage', () => {
    expect(sharedSource(searched).params).toEqual({
      q: 'birthday',
      from: '2026-01-01',
      until: '2026-03-01',
      media: 'photo,video',
      accounts: 'a_ming',
      inIcloud: 'true',
      sharedAlbums: 'true',
    })
    // The filters only the library's photos have are left out.
    const library = { ...searched, favorite: true, place: 'Taipei', album: 'al_1', person: 'p_7' }
    expect(sharedSource(library).params).toEqual(sharedSource(searched).params)
  })

  it('counts one album in the order things were taken, without the whole part', () => {
    const params = sharedAlbumSearch(searched, 'sa_1').params
    expect(params).toMatchObject({ q: 'birthday', sharedAlbum: 'sa_1', order: 'taken' })
    expect(params).not.toHaveProperty('sharedAlbums')
  })

  it('knows the filters it cannot apply, and drops them', () => {
    expect(libraryFilters(searched)).toBe(false)
    for (const set of [
      { favorite: true },
      { location: 'without' as const },
      { place: 'Taipei' },
      { camera: 'iPhone 15 Pro' },
      { album: 'al_1' },
      { source: 'scene-tags' },
      { person: 'p_7' },
    ]) {
      const state = { ...searched, ...set }
      expect(libraryFilters(state)).toBe(true)
      expect(withoutLibraryFilters(state)).toEqual(searched)
    }
  })
})
