import i18n from 'i18next'
import { describe, expect, it } from 'vitest'

import type { SearchSuggestions } from '@/api/types'

import { applyOption, recentLabel, suggestionGroups } from './search-options'
import { emptySearch } from './search-state'

const suggestions: SearchSuggestions = {
  albums: [{ id: 'al_1', accountId: 'a', name: 'Japan 2024', count: 172, cover: null }],
  keywords: [],
  places: [
    {
      name: 'Shibuya, Tokyo',
      count: 40,
      placeName: {
        short: { en: 'Shibuya, Tokyo', zhHant: '\u6771\u4eac\u90fd\u6f80\u8c37\u5340' },
        full: {
          en: 'Shibuya, Tokyo, Japan',
          zhHant: '\u65e5\u672c\u6771\u4eac\u90fd\u6f80\u8c37\u5340',
        },
        country: 'JP',
      },
    },
  ],
  cameras: [{ model: 'EOS R6', count: 12 }],
  labels: [{ name: 'coast', source: { namespace: 'scene-tags', name: 'Scene tags' }, count: 9 }],
  people: [
    {
      id: 'p_1',
      accountId: 'a',
      name: 'Alex Example',
      count: 7,
      avatar: '/api/v1/people/p_1/avatar?v=1',
    },
  ],
  files: [],
}

describe('search suggestions', () => {
  it('come in groups, in the order they are shown, without empty groups', () => {
    const groups = suggestionGroups(suggestions)
    expect(groups.map((g) => g.group)).toEqual(['albums', 'people', 'places', 'cameras', 'labels'])
    expect(groups.flatMap((g) => g.options).map((o) => o.kind)).toEqual([
      'album',
      'person',
      'place',
      'camera',
      'label',
    ])
    // A server without people.
    expect(
      suggestionGroups({ ...suggestions, people: undefined }).map((g) => g.group),
    ).not.toContain('people')
    expect(suggestionGroups(undefined)).toEqual([])
  })

  it('name a place in the language shown, the name its filter takes', () => {
    const place = (language: string) =>
      suggestionGroups(suggestions, language)
        .flatMap((g) => g.options)
        .find((o) => o.kind === 'place')
    expect(place('en')).toEqual({ kind: 'place', name: 'Shibuya, Tokyo', count: 40 })
    expect(place('zh-TW')).toEqual({
      kind: 'place',
      name: '\u6771\u4eac\u90fd\u6f80\u8c37\u5340',
      count: 40,
    })
  })

  it('filter by a person, leaving the words', () => {
    const state = { ...emptySearch, q: 'alex', favorite: true }
    expect(
      applyOption(state, {
        kind: 'person',
        id: 'p_1',
        name: 'Alex Example',
        count: 7,
        avatar: null,
      }),
    ).toEqual({ ...state, q: '', person: 'p_1' })
  })

  it('become a filter (album, place, camera) or the words (keyword, label)', () => {
    const state = { ...emptySearch, q: 'ja', favorite: true, location: 'without' as const }
    expect(
      applyOption(state, { kind: 'album', id: 'al_1', name: 'Japan', count: 1, cover: null }),
    ).toEqual({ ...state, q: '', album: 'al_1' })
    // A place needs items with a location.
    expect(applyOption(state, { kind: 'place', name: 'Shibuya, Tokyo', count: 1 })).toEqual({
      ...state,
      q: '',
      place: 'Shibuya, Tokyo',
      location: 'any',
    })
    expect(applyOption(state, { kind: 'camera', model: 'EOS R6', count: 1 })).toEqual({
      ...state,
      q: '',
      camera: 'EOS R6',
    })
    expect(applyOption(state, { kind: 'keyword', text: 'beach', count: 1 })).toEqual({
      ...state,
      q: 'beach',
    })
    expect(
      applyOption(state, { kind: 'label', name: 'coast', source: 'Scene tags', count: 1 }),
    ).toEqual({ ...state, q: 'coast' })
  })

  it('bring a recent search back whole, and say what it was', () => {
    const recent = { kind: 'recent' as const, query: 'q=sea&favorite=true&inIcloud=false' }
    expect(applyOption(emptySearch, recent)).toEqual({
      ...emptySearch,
      q: 'sea',
      favorite: true,
      storage: 'vault',
    })
    const t = i18n.getFixedT('en')
    expect(recentLabel(t, recent.query)).toEqual({ text: 'sea', detail: '2 filters' })
    expect(recentLabel(t, 'favorite=true')).toEqual({ text: 'Filters only', detail: '1 filter' })
    expect(recentLabel(t, 'q=cat')).toEqual({ text: 'cat', detail: '' })
  })
})
