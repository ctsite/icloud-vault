import { describe, expect, it } from 'vitest'

import { isNavCurrent, libraryNav, settingsNav } from './nav-config'

const current = (path: string) =>
  libraryNav(true)
    .filter((entry) => isNavCurrent(entry, path))
    .map((entry) => entry.key)

describe('the current navigation entry', () => {
  it('is the page itself, and Photos only on the timeline', () => {
    expect(current('/')).toEqual(['photos'])
    expect(current('/albums/x')).toEqual(['albums'])
    expect(current('/search')).toEqual([])
  })

  it('is Albums for the pages reached from Albums › Other', () => {
    for (const path of ['/hidden', '/trash', '/left-icloud'])
      expect(current(path)).toEqual(['albums'])
  })

  it('is Files for its pages and the preview', () => {
    expect(current('/files')).toEqual(['files'])
    expect(current('/files/trash')).toEqual(['files'])
    expect(current('/file/fi_1')).toEqual(['files'])
  })

  it('has Files only for those who see files', () => {
    expect(libraryNav(false).map((entry) => entry.key)).toEqual(['photos', 'albums'])
    expect(libraryNav(true).map((entry) => entry.key)).toEqual(['photos', 'albums', 'files'])
  })
})

describe('the settings list', () => {
  it('gives everyone the accounts, the vault and their own settings', () => {
    const groups = settingsNav(false)
    expect(groups.map((g) => g.label)).toEqual([null, 'mine'])
    expect(groups.flatMap((g) => g.entries.map((e) => e.key))).toEqual([
      'accounts',
      'vault',
      'security',
      'appearance',
      'notifications',
    ])
  })

  it('adds the overview and the administration group for administrators', () => {
    const groups = settingsNav(true)
    expect(groups.map((g) => g.label)).toEqual([null, 'mine', 'administration'])
    const overview = groups[0]?.entries[0]
    expect(overview?.key).toBe('overview')
    if (!overview) throw new Error('no overview')
    expect(isNavCurrent(overview, '/settings')).toBe(true)
    expect(isNavCurrent(overview, '/settings/overview')).toBe(true)
    expect(isNavCurrent(overview, '/settings/accounts')).toBe(false)
  })
})
