import { afterEach, describe, expect, it } from 'vitest'

import { forgetSearches, recentSearches, rememberSearch } from './recent-searches'
import { emptySearch } from './search-state'

afterEach(() => window.localStorage.clear())

describe('recent searches', () => {
  it('keeps the last eight, newest first, without repeats', () => {
    for (let i = 0; i < 10; i += 1) rememberSearch('u_1', { ...emptySearch, q: `word ${i}` }, i)
    rememberSearch('u_1', { ...emptySearch, q: 'word 5' }, 20)
    const recent = recentSearches('u_1')
    expect(recent).toHaveLength(8)
    expect(recent[0]).toEqual({ query: 'q=word+5', at: 20 })
    expect(recent.map((r) => r.query)).not.toContain('q=word+0')
    expect(new Set(recent.map((r) => r.query)).size).toBe(8)
  })

  it("keeps each user's apart, and forgets them", () => {
    rememberSearch('u_1', { ...emptySearch, q: 'cat' })
    rememberSearch('u_2', { ...emptySearch, favorite: true })
    expect(recentSearches('u_1').map((r) => r.query)).toEqual(['q=cat'])
    expect(recentSearches('u_2').map((r) => r.query)).toEqual(['favorite=true'])
    forgetSearches('u_1')
    expect(recentSearches('u_1')).toEqual([])
    expect(recentSearches('u_2')).toHaveLength(1)
  })

  it('remembers nothing for an empty search, and survives what storage holds', () => {
    rememberSearch('u_1', emptySearch)
    expect(recentSearches('u_1')).toEqual([])
    window.localStorage.setItem('icloud-vault.recent-searches.u_1', '{not json')
    expect(recentSearches('u_1')).toEqual([])
    window.localStorage.setItem(
      'icloud-vault.recent-searches.u_1',
      JSON.stringify([{ query: 'q=sea', at: 1 }, { query: 4 }, 'x', { query: 'nope=1', at: 2 }]),
    )
    expect(recentSearches('u_1')).toEqual([{ query: 'q=sea', at: 1 }])
  })
})
