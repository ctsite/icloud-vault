/**
 * What a grid remembers between visits: each laid-out group's height (so a
 * group keeps its true height after its items leave memory), the average
 * aspect ratio estimates are made with, where each history entry was
 * scrolled to, and the grid size the viewer chose.
 */

/** A point in the list: the item (or group fraction) at a height on screen. */
export interface Anchor {
  /** The group's key (`YYYY-MM-DD`, `YYYY-MM`, `#n`). */
  section: string
  /** The item at the anchor, when its group is laid out. */
  id: string | null
  /** Its index within the group. */
  within: number
  /** Without an item: how far into the group's tiles, 0 to 1. */
  fraction: number
  /** The anchor's distance below the top of the window, in px. */
  offset: number
}

interface Memory {
  heights: Map<string, number>
  average: number | null
}

const memories = new Map<string, Memory>()

/** The memory of a list (by its key), kept for the few lists visited last. */
export function memoryOf(list: string): Memory {
  let found = memories.get(list)
  if (found) {
    memories.delete(list)
  } else {
    found = { heights: new Map(), average: null }
  }
  memories.set(list, found)
  if (memories.size > 12) {
    const oldest = memories.keys().next().value
    if (oldest !== undefined) memories.delete(oldest)
  }
  return found
}

const scrollKey = 'icloud-vault.grid-scroll'

interface SavedScroll {
  list: string
  anchor: Anchor
  /** The item opened from this entry (the viewer may move on from it). */
  opened: string | null
}

function readAll(): Map<string, SavedScroll> {
  try {
    const saved = JSON.parse(window.sessionStorage.getItem(scrollKey) ?? '[]') as unknown
    return new Map(Array.isArray(saved) ? (saved as [string, SavedScroll][]) : [])
  } catch {
    return new Map()
  }
}

/** Remembers where a history entry was scrolled to (the last 40 entries). */
export function saveScroll(entry: string, saved: SavedScroll): void {
  try {
    const all = readAll()
    all.delete(entry)
    all.set(entry, saved)
    const kept = [...all].slice(-40)
    window.sessionStorage.setItem(scrollKey, JSON.stringify(kept))
  } catch {
    // Storage may be unavailable: the grid then starts at the top.
  }
}

/** Where a history entry was scrolled to, if it showed this list. */
export function savedScroll(entry: string, list: string): SavedScroll | null {
  const found = readAll().get(entry)
  return found?.list === list ? found : null
}

const sizeKey = 'icloud-vault.grid-size'

export type GridSize = 'small' | 'medium' | 'large'

export function savedSize(): GridSize {
  try {
    const value = window.localStorage.getItem(sizeKey)
    return value === 'small' || value === 'large' ? value : 'medium'
  } catch {
    return 'medium'
  }
}

export function saveSize(size: GridSize): void {
  try {
    window.localStorage.setItem(sizeKey, size)
  } catch {
    // Not remembered; the default applies next time.
  }
}
