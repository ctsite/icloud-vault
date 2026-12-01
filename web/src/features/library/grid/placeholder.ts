/**
 * How a group whose items have not arrived is drawn: painted, not built
 * from elements (a fling crosses thousands of such groups), as rows of
 * tiles where its photos will be. Phones: the square cells it will have.
 * Desktops: rows at the target height cut into tiles of the list's average
 * shape, the last row only as long as its items. The group's estimated
 * height is kept as it is; this only paints inside it.
 */
import type { CSSProperties } from 'react'

import type { Metrics } from './model'

export interface PlaceholderShape {
  /** Width of each tile (px, fractional), and the space between. */
  cell: number
  gap: number
  /** Height of a row. */
  row: number
  /** Tiles in a full row. */
  columns: number
  /** Top of the last row, and how wide its tiles reach (px). */
  lastTop: number
  lastWidth: number
}

/** The tiles a group of `count` items is drawn as, in a body `body` px tall. */
export function placeholderShape(
  metrics: Metrics,
  count: number,
  body: number,
  average: number,
): PlaceholderShape {
  const tiles = metrics.tiles
  const width = metrics.width
  if (tiles.kind === 'square') {
    const cell = (width - tiles.gap * (tiles.columns - 1)) / tiles.columns
    const row = Math.max(1, Math.round(cell))
    const rows = Math.max(1, Math.ceil(count / tiles.columns))
    const last = count - tiles.columns * (rows - 1)
    return {
      cell,
      gap: tiles.gap,
      row,
      columns: tiles.columns,
      lastTop: (rows - 1) * (row + tiles.gap),
      lastWidth: Math.min(width, last * (cell + tiles.gap) - tiles.gap),
    }
  }
  const columns = Math.max(
    1,
    Math.round((width + tiles.gap) / (average * tiles.target + tiles.gap)),
  )
  const cell = (width - tiles.gap * (columns - 1)) / columns
  const rows = Math.max(1, Math.round((body + tiles.gap) / (tiles.target + tiles.gap)))
  const last = Math.min(columns, Math.max(1, count - columns * (rows - 1)))
  return {
    cell,
    gap: tiles.gap,
    row: tiles.target,
    columns,
    lastTop: (rows - 1) * (tiles.target + tiles.gap),
    lastWidth: Math.min(width, last * (cell + tiles.gap) - tiles.gap),
  }
}

/** The paint for a shape: muted rows, the background between tiles, the last row cut short. */
export function placeholderStyle(shape: PlaceholderShape, width: number): CSSProperties {
  const { cell, gap, row, lastTop, lastWidth } = shape
  const pitch = cell + gap
  const style: CSSProperties = {
    backgroundImage: `repeating-linear-gradient(to right, transparent 0 ${cell}px, var(--background) ${cell}px ${pitch}px), repeating-linear-gradient(to bottom, var(--muted) 0 ${row}px, transparent ${row}px ${row + gap}px)`,
  }
  if (lastWidth < width - 0.5) {
    style.clipPath = `polygon(0 0, 100% 0, 100% ${lastTop}px, ${lastWidth}px ${lastTop}px, ${lastWidth}px 100%, 0 100%)`
  }
  return style
}
