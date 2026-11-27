import i18n from 'i18next'
import { describe, expect, it } from 'vitest'

import { appFor, glyphOf, isWaiting, kindLabel } from './kinds'
import { choose, chooseAll, emptySelection, keepListed } from './selection'
import { selectionUpdate } from './settings'

import '@/i18n'

const en = i18n.getFixedT('en')

describe('what a file is', () => {
  it('names the kind by the extension, and an app’s folder as such', () => {
    expect(kindLabel(en, { kind: 'file', extension: 'numbers', appFolder: false })).toBe(
      'Numbers spreadsheet',
    )
    expect(kindLabel(en, { kind: 'file', extension: 'xyz', appFolder: false })).toBe('XYZ file')
    expect(kindLabel(en, { kind: 'folder', extension: null, appFolder: true })).toBe(
      "An app's folder",
    )
  })

  it('gives the top level’s Desktop a computer, other folders a folder', () => {
    expect(glyphOf({ kind: 'folder', extension: null, name: 'Desktop' }, true)).toBe('desktop')
    expect(glyphOf({ kind: 'folder', extension: null, name: 'Desktop' }, false)).toBe('folder')
    expect(glyphOf({ kind: 'file', extension: 'heic', name: 'a.heic' })).toBe('image')
  })

  it('says which app opens a package, and what waits for its download', () => {
    expect(appFor('key')).toBe('Keynote')
    expect(appFor('pdf')).toBeNull()
    expect(isWaiting({ state: 'pending' })).toBe(true)
    expect(isWaiting({ state: 'verified' })).toBe(false)
  })
})

describe('choosing files', () => {
  const list = ['a', 'b', 'c', 'd'].map((id) => ({ id }))

  it('chooses one, then a range from it with shift', () => {
    let state = choose(emptySelection(), list, 1, false)
    state = choose(state, list, 3, true)
    expect([...state.items.keys()]).toEqual(['b', 'c', 'd'])
    // A shift-click on a chosen one takes the range away again.
    state = choose(state, list, 2, true)
    expect([...state.items.keys()]).toEqual(['d'])
  })

  it('chooses everything, and keeps only what is still listed', () => {
    const all = chooseAll(list)
    expect(all.items.size).toBe(4)
    expect([...keepListed(all, list.slice(0, 2)).items.keys()]).toEqual(['a', 'b'])
  })
})

describe('the files settings a change sends', () => {
  const saved = { folders: ['k1'], newFolders: true, exclude: [], maxFileBytes: null }

  it('leaves the folders out when they did not change', () => {
    const update = selectionUpdate({ ...saved, exclude: ['*.tmp'] }, saved)
    expect(update).toEqual({ newFolders: true, exclude: ['*.tmp'], maxFileBytes: null })
    expect('folders' in update).toBe(false)
  })

  it('sends the folders when they changed, null for every one', () => {
    expect(selectionUpdate({ ...saved, folders: ['k1', 'k2'] }, saved).folders).toEqual([
      'k1',
      'k2',
    ])
    const all = selectionUpdate({ ...saved, folders: null }, saved)
    expect('folders' in all && all.folders).toBe(null)
  })
})
