import { describe, expect, it } from 'vitest'

import { isNavCurrent, mainNav } from './nav-config'

const current = (path: string, phone: boolean) =>
  mainNav.filter((entry) => isNavCurrent(entry, path, phone)).map((entry) => entry.key)

describe('the current navigation entry', () => {
  it('is the page itself, and the photos only on the timeline', () => {
    expect(current('/', false)).toEqual(['photos'])
    expect(current('/albums/x', false)).toEqual(['albums'])
    expect(current('/search', true)).toEqual(['search'])
    expect(current('/me/sessions', true)).toEqual(['me'])
  })

  it('is Albums for pages reached from Albums › Other, and Me on phones for the vault', () => {
    for (const path of ['/hidden', '/trash', '/left-icloud']) {
      expect(current(path, false)).toEqual(['albums'])
    }
    expect(current('/hidden', true)).toEqual(['albums'])
    expect(current('/trash', true)).toEqual(['me'])
    expect(current('/left-icloud', true)).toEqual(['me'])
  })
})
