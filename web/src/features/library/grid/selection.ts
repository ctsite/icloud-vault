/**
 * Selection in a photo grid: which items are chosen (kept whole, because the
 * action bar counts kinds and checks each item's account), where a
 * shift-click range starts, and whether selection mode is on. The rules are
 * plain functions; `useGridSelection` keeps them in React state for a page
 * and its grid.
 */
import { useMemo, useState } from 'react'

import type { AssetSummary } from '@/api/types'

export interface SelectionState {
  /** Chosen items by id. */
  items: ReadonlyMap<string, AssetSummary>
  /** Absolute index of the item chosen last: a shift-click selects from here. */
  anchor: number | null
  /** Selection mode is on (it may be on with nothing chosen yet). */
  active: boolean
}

export const noSelection: SelectionState = { items: new Map(), anchor: null, active: false }

/** Selects or deselects one item, and makes it the start of the next range. */
export function toggle(state: SelectionState, item: AssetSummary, index: number): SelectionState {
  const items = new Map(state.items)
  if (items.has(item.id)) items.delete(item.id)
  else items.set(item.id, item)
  return { items, anchor: index, active: true }
}

/** Selects or deselects several items at once (a day from its header, a range). */
export function setMany(
  state: SelectionState,
  chosen: Iterable<AssetSummary>,
  selected: boolean,
  anchor: number | null = state.anchor,
): SelectionState {
  const items = new Map(state.items)
  for (const item of chosen) {
    if (selected) items.set(item.id, item)
    else items.delete(item.id)
  }
  return { items, anchor, active: true }
}

/** The indexes from the range's start to `index`, in list order. */
export function rangeBounds(anchor: number | null, index: number): [number, number] {
  if (anchor === null) return [index, index]
  return anchor <= index ? [anchor, index] : [index, anchor]
}

/** Indexes in `[from, to]` whose items are not loaded yet. */
export function missingIn(
  itemAt: (index: number) => AssetSummary | undefined,
  from: number,
  to: number,
): number[] {
  const out: number[] = []
  for (let i = from; i <= to; i += 1) if (!itemAt(i)) out.push(i)
  return out
}

/**
 * Shift-click: everything from the range's start to `index` takes the state
 * the clicked item gets (selected, unless it was selected already). The
 * start stays where it was, so the range can be changed again.
 */
export function selectRange(
  state: SelectionState,
  itemAt: (index: number) => AssetSummary | undefined,
  index: number,
): SelectionState {
  const clicked = itemAt(index)
  if (!clicked) return state
  const selected = !state.items.has(clicked.id)
  const [from, to] = rangeBounds(state.anchor, index)
  const chosen: AssetSummary[] = []
  for (let i = from; i <= to; i += 1) {
    const item = itemAt(i)
    if (item) chosen.push(item)
  }
  return setMany(state, chosen, selected, state.anchor ?? index)
}

/** A drag from `start` over to `index`: the items in between take `selected`, over the selection the drag began with. */
export function dragRange(
  before: SelectionState,
  itemAt: (index: number) => AssetSummary | undefined,
  start: number,
  index: number,
  selected: boolean,
): SelectionState {
  const [from, to] = rangeBounds(start, index)
  const chosen: AssetSummary[] = []
  for (let i = from; i <= to; i += 1) {
    const item = itemAt(i)
    if (item) chosen.push(item)
  }
  return setMany(before, chosen, selected, start)
}

/** How much of a group is chosen. */
export function groupState(
  state: SelectionState,
  items: readonly AssetSummary[],
): { chosen: number; all: boolean } {
  let chosen = 0
  for (const item of items) if (state.items.has(item.id)) chosen += 1
  return { chosen, all: items.length > 0 && chosen === items.length }
}

/** The chosen items by kind, as the action bar says it: photos, videos and Live Photos. */
export function summarize(items: Iterable<AssetSummary>): {
  photos: number
  videos: number
  live: number
  total: number
} {
  let photos = 0
  let videos = 0
  let live = 0
  for (const item of items) {
    if (item.kind === 'video') videos += 1
    else if (item.flags.includes('live')) live += 1
    else photos += 1
  }
  return { photos, videos, live, total: photos + videos + live }
}

/** Keeps only chosen items that are still in the list (after a removal elsewhere). */
export function keepOnly(state: SelectionState, ids: ReadonlySet<string>): SelectionState {
  let changed = false
  const items = new Map<string, AssetSummary>()
  for (const [id, item] of state.items) {
    if (ids.has(id)) items.set(id, item)
    else changed = true
  }
  return changed ? { ...state, items } : state
}

/** A page's selection, shared by its grid and its action bar. */
export interface GridSelection extends SelectionState {
  count: number
  has: (id: string) => boolean
  /** Turns selection mode on with nothing chosen. */
  start: () => void
  /** Leaves selection mode, forgetting what was chosen. */
  exit: () => void
  /** Deselects everything, staying in selection mode. */
  clear: () => void
  update: (change: (state: SelectionState) => SelectionState) => void
}

export function useGridSelection(): GridSelection {
  const [state, setState] = useState<SelectionState>(noSelection)
  // The actions stay the same function from render to render.
  const actions = useMemo(
    () => ({
      start: () => setState((s) => (s.active ? s : { ...s, active: true })),
      exit: () => setState((s) => (s === noSelection ? s : noSelection)),
      clear: () => setState((s) => ({ ...s, items: new Map(), anchor: null })),
      update: setState,
    }),
    [],
  )
  return useMemo(
    () => ({
      ...state,
      ...actions,
      count: state.items.size,
      has: (id: string) => state.items.has(id),
    }),
    [state, actions],
  )
}
