import { describe, expect, it } from 'vitest'

import type { AlbumSummary } from '@/api/types'

import {
  albumCount,
  albumTree,
  ancestorsOf,
  childrenOf,
  folderCovers,
  topCounts,
} from './album-tree'

let n = 0
function album(name: string, extra: Partial<AlbumSummary> = {}): AlbumSummary {
  n += 1
  return {
    id: name,
    accountId: 'a',
    name,
    kind: 'album',
    parentId: null,
    position: n,
    count: 3,
    covers: [{ id: `${name}-cover`, thumb: null, color: '#000000' }],
    firstDay: null,
    lastDay: null,
    ...extra,
  }
}

const folder = (name: string, extra: Partial<AlbumSummary> = {}) =>
  album(name, { kind: 'folder', count: 0, covers: [], ...extra })

describe('the album tree', () => {
  const list = [
    album('Beach'),
    folder('Trips'),
    album('Japan', { parentId: 'Trips', position: 2 }),
    album('Kyoto', { parentId: 'Trips', position: 1 }),
    folder('Earlier', { parentId: 'Trips', position: 3 }),
    album('Paris', { parentId: 'Earlier', position: 1 }),
    album('Empty', { parentId: 'Earlier', position: 2, covers: [], count: 0 }),
    album('Seoul', { parentId: 'Earlier', position: 3 }),
    album('Rome', { parentId: 'Earlier', position: 4 }),
    album('Garden'),
  ]
  const tree = albumTree(list)

  it("keeps the top in the list's order and a folder in iCloud's", () => {
    expect(childrenOf(tree, null).map((a) => a.id)).toEqual(['Beach', 'Trips', 'Garden'])
    expect(childrenOf(tree, 'Trips').map((a) => a.id)).toEqual(['Kyoto', 'Japan', 'Earlier'])
  })

  it('counts the albums inside a folder, nested ones too', () => {
    expect(albumCount(tree, 'Trips')).toBe(6)
    expect(albumCount(tree, 'Earlier')).toBe(4)
    expect(topCounts(tree)).toEqual({ albums: 2, folders: 1 })
  })

  it("shows a folder by its first four albums' covers, skipping empty ones", () => {
    expect(folderCovers(tree, 'Trips').map((c) => c.id)).toEqual([
      'Kyoto-cover',
      'Japan-cover',
      'Paris-cover',
      'Seoul-cover',
    ])
  })

  it('finds the folders above an album, outermost first', () => {
    expect(ancestorsOf(tree, 'Paris').map((a) => a.id)).toEqual(['Trips', 'Earlier'])
    expect(ancestorsOf(tree, 'Beach')).toEqual([])
  })

  it('puts an album whose folder it cannot see at the top', () => {
    const orphan = albumTree([album('Lost', { parentId: 'Gone' })])
    expect(childrenOf(orphan, null).map((a) => a.id)).toEqual(['Lost'])
  })

  it('does not loop on a folder that is its own ancestor', () => {
    const loop = albumTree([folder('A', { parentId: 'B' }), folder('B', { parentId: 'A' })])
    expect(ancestorsOf(loop, 'A').map((a) => a.id)).toEqual(['B'])
  })
})
