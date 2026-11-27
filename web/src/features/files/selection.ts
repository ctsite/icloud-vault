/**
 * Choosing files and folders in a list: which are chosen (kept whole, for
 * the bar's counts), where a shift-click range starts, and whether
 * selection mode is on.
 */
import { useMemo, useState } from 'react'

export interface Selectable {
  id: string
}

export interface FileSelectionState<T extends Selectable> {
  items: ReadonlyMap<string, T>
  anchor: number | null
  active: boolean
}

export function emptySelection<T extends Selectable>(): FileSelectionState<T> {
  return { items: new Map(), anchor: null, active: false }
}

/** Selects or deselects one item; with `range`, everything from the anchor takes its new state. */
export function choose<T extends Selectable>(
  state: FileSelectionState<T>,
  list: readonly T[],
  index: number,
  range: boolean,
): FileSelectionState<T> {
  const item = list[index]
  if (!item) return state
  const items = new Map(state.items)
  const selected = !items.has(item.id)
  if (range && state.anchor !== null) {
    const [from, to] = state.anchor <= index ? [state.anchor, index] : [index, state.anchor]
    for (let i = from; i <= to; i += 1) {
      const each = list[i]
      if (!each) continue
      if (selected) items.set(each.id, each)
      else items.delete(each.id)
    }
    return { items, anchor: state.anchor, active: true }
  }
  if (selected) items.set(item.id, item)
  else items.delete(item.id)
  return { items, anchor: index, active: true }
}

/** Everything in the list chosen. */
export function chooseAll<T extends Selectable>(list: readonly T[]): FileSelectionState<T> {
  return { items: new Map(list.map((item) => [item.id, item])), anchor: null, active: true }
}

/** Keeps only chosen items still in the list (after a change elsewhere). */
export function keepListed<T extends Selectable>(
  state: FileSelectionState<T>,
  list: readonly T[],
): FileSelectionState<T> {
  const ids = new Set(list.map((item) => item.id))
  let changed = false
  const items = new Map<string, T>()
  for (const [id, item] of state.items) {
    if (ids.has(id)) items.set(id, item)
    else changed = true
  }
  return changed ? { ...state, items } : state
}

export interface FileSelection<T extends Selectable> extends FileSelectionState<T> {
  count: number
  has: (id: string) => boolean
  start: () => void
  exit: () => void
  clear: () => void
  update: (change: (state: FileSelectionState<T>) => FileSelectionState<T>) => void
}

export function useFileSelection<T extends Selectable>(): FileSelection<T> {
  const [state, setState] = useState<FileSelectionState<T>>(emptySelection)
  const actions = useMemo(
    () => ({
      start: () => setState((s) => (s.active ? s : { ...s, active: true })),
      exit: () => setState(emptySelection<T>()),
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
