import { describe, expect, it } from 'vitest'

import type { AssetSummary } from '@/api/types'

import {
  dragRange,
  groupState,
  keepOnly,
  missingIn,
  noSelection,
  rangeBounds,
  selectRange,
  setMany,
  summarize,
  toggle,
} from './selection'

function item(id: string, kind: 'photo' | 'video' = 'photo', live = false): AssetSummary {
  return {
    id,
    accountId: 'a_ming',
    localTime: '2026-11-23T12:00:00',
    day: '2026-11-23',
    kind,
    flags: live ? ['live'] : [],
    favorite: false,
    area: 'library',
    inIcloud: true,
    width: 4032,
    height: 3024,
    durationMs: kind === 'video' ? 42_000 : null,
    thumb: null,
    color: '#888888',
  }
}

/** A list of 1,000 items in pages of 120: only some pages have arrived. */
function list(loaded: number[][]) {
  const items = new Map<number, AssetSummary>()
  for (const [from, to] of loaded) {
    for (let i = from ?? 0; i < (to ?? 0); i += 1) items.set(i, item(`i${i}`))
  }
  return (index: number) => items.get(index)
}

const ids = (state: { items: ReadonlyMap<string, AssetSummary> }) => [...state.items.keys()].sort()

describe('selection', () => {
  it('toggles an item, turning selection mode on, and remembers it as the range start', () => {
    const one = toggle(noSelection, item('a'), 4)
    expect(one.active).toBe(true)
    expect(ids(one)).toEqual(['a'])
    expect(one.anchor).toBe(4)
    const none = toggle(one, item('a'), 4)
    expect(ids(none)).toEqual([])
    expect(none.active).toBe(true)
  })

  it('selects a range with shift, across pages, from the item chosen last', () => {
    const itemAt = list([
      [0, 120],
      [120, 240],
    ])
    let state = toggle(noSelection, item('i100'), 100)
    state = selectRange(state, itemAt, 130)
    expect(state.items.size).toBe(31)
    expect(state.items.has('i100')).toBe(true)
    expect(state.items.has('i119')).toBe(true)
    expect(state.items.has('i120')).toBe(true)
    expect(state.items.has('i130')).toBe(true)
    // The start stays: a second shift-click changes the range from the same place.
    expect(state.anchor).toBe(100)
    state = selectRange(state, itemAt, 90)
    expect(state.items.has('i90')).toBe(true)
  })

  it('deselects a range when the clicked item was selected', () => {
    const itemAt = list([[0, 200]])
    let state = setMany(
      noSelection,
      Array.from({ length: 50 }, (_, i) => item(`i${i}`)),
      true,
      0,
    )
    state = { ...state, anchor: 10 }
    state = selectRange(state, itemAt, 20)
    expect(state.items.has('i10')).toBe(false)
    expect(state.items.has('i15')).toBe(false)
    expect(state.items.has('i20')).toBe(false)
    expect(state.items.has('i9')).toBe(true)
    expect(state.items.has('i21')).toBe(true)
  })

  it('says which items of a range are not loaded yet', () => {
    const itemAt = list([
      [0, 120],
      [240, 360],
    ])
    const [from, to] = rangeBounds(250, 100)
    expect([from, to]).toEqual([100, 250])
    const missing = missingIn(itemAt, from, to)
    expect(missing[0]).toBe(120)
    expect(missing.at(-1)).toBe(239)
    expect(missing).toHaveLength(120)
  })

  it('drags over a range from the selection the drag began with', () => {
    const itemAt = list([[0, 100]])
    const base = setMany(noSelection, [item('i50')], true, 50)
    const far = dragRange(base, itemAt, 10, 20, true)
    expect(far.items.size).toBe(12)
    // Dragging back shrinks the range again: it is always from the base.
    const back = dragRange(base, itemAt, 10, 12, true)
    expect(ids(back)).toEqual(['i10', 'i11', 'i12', 'i50'])
  })

  it('selects and deselects a whole day', () => {
    const day = Array.from({ length: 7 }, (_, i) => item(`d${i}`))
    let state = toggle(noSelection, item('d2'), 2)
    expect(groupState(state, day)).toEqual({ chosen: 1, all: false })
    state = setMany(state, day, true)
    expect(groupState(state, day)).toEqual({ chosen: 7, all: true })
    state = setMany(state, day, false)
    expect(groupState(state, day)).toEqual({ chosen: 0, all: false })
    expect(state.active).toBe(true)
  })

  it('counts photos, videos and Live Photos for the bar', () => {
    const chosen = [
      ...Array.from({ length: 9 }, (_, i) => item(`p${i}`)),
      item('v1', 'video'),
      item('v2', 'video'),
      item('l1', 'photo', true),
    ]
    expect(summarize(chosen)).toEqual({ photos: 9, videos: 2, live: 1, total: 12 })
  })

  it('forgets items that left the list', () => {
    const state = setMany(noSelection, [item('a'), item('b'), item('c')], true)
    expect(ids(keepOnly(state, new Set(['a', 'c'])))).toEqual(['a', 'c'])
    expect(keepOnly(state, new Set(['a', 'b', 'c']))).toBe(state)
  })
})
