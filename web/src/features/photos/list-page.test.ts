import { describe, expect, it } from 'vitest'

import { listSource } from '@/features/library/list-source'

import { albumsListPage } from './list-page'
import { emptySearch, searchSource } from './search-state'
import { smartParams } from './smart-albums'

const page = (params: Record<string, string | boolean | string[]>) =>
  albumsListPage(listSource(params).params)

describe('the page of a list', () => {
  it('is the album, the shared library or the smart album', () => {
    expect(page({ album: 'al 1' })).toBe('/albums/al%201')
    expect(page({ library: 'lib_1' })).toBe('/albums/shared/lib_1')
    expect(page({ ...smartParams('live_photos') })).toBe('/albums/smart/live_photos')
    expect(page({ ...smartParams('favorites'), accounts: ['a_hua'] })).toBe(
      '/albums/smart/favorites?account=a_hua',
    )
    expect(page({ ...smartParams('videos'), accounts: ['a', 'b'] })).toBe('/albums/smart/videos')
  })

  it('is the search page, with the same words and filters, for a search', () => {
    const state = {
      ...emptySearch,
      q: 'kyoto',
      from: '2024-01-01',
      to: '2024-12-31',
      album: 'al_1',
      favorite: true,
      storage: 'vault' as const,
    }
    expect(page(searchSource(state).params)).toBe(
      '/search?q=kyoto&from=2024-01-01&favorite=true&inIcloud=false&album=al_1&to=2024-12-31',
    )
    expect(page({ favorite: true, inIcloud: false })).toBe('/search?favorite=true&inIcloud=false')
  })

  it('is none of these for the timeline, or a list no page of this area shows', () => {
    expect(page({})).toBeNull()
    expect(page({ accounts: ['a_ming'] })).toBeNull()
    expect(page({ accounts: ['a_ming'], kind: 'photo' })).toBeNull()
    expect(page({ favorite: true, area: 'library' })).toBeNull()
  })
})
