/**
 * Where the tiles of a group go: rows of nearly the same height built from
 * each item's aspect ratio (the justified layout of the desktop grids), or a
 * square grid with a fixed number of columns (phones). Both work from sizes
 * alone, before any image loads. Positions are whole pixels, so a list of
 * many groups adds up without drift.
 */

/** One row of tiles: its top within the group, its height, and each tile's left edge and width. */
export interface Row {
  top: number
  height: number
  /** Index (within the group) of the row's first item. */
  start: number
  /** Left edge of each tile, in order. */
  x: number[]
  /** Width of each tile, in order. */
  width: number[]
}

export interface GroupLayout {
  rows: Row[]
  /** The rows' total height, gaps included. */
  height: number
}

export interface JustifyOptions {
  /** The width rows fill. */
  width: number
  /** The height rows aim for. */
  target: number
  /** Space between tiles, across and down. */
  gap: number
}

/** Width over height, kept within what a tile can show sensibly. */
export function aspectOf(width: number, height: number): number {
  if (!(width > 0) || !(height > 0)) return 1
  return Math.min(8, Math.max(0.25, width / height))
}

/** Splits a row of `count` tiles over `width`, in whole pixels, in proportion to `weights`. */
function spreadWidths(
  weights: readonly number[],
  width: number,
  gap: number,
): [number[], number[]] {
  const total = weights.reduce((sum, w) => sum + w, 0)
  const room = width - gap * (weights.length - 1)
  const xs: number[] = []
  const ws: number[] = []
  let edge = 0
  let used = 0
  for (const weight of weights) {
    used += weight
    const left = Math.round(edge)
    const right = Math.round((used / total) * room + gap * xs.length)
    xs.push(left)
    ws.push(Math.max(1, right - left))
    edge = right + gap
  }
  return [xs, ws]
}

/**
 * Rows of nearly constant height. Each row takes items until it would be
 * shorter than the target, keeping the item or not by which leaves the row
 * nearer the target; the row is then stretched to fill the width exactly.
 * The last row keeps the target height and is not stretched.
 */
export function justify(aspects: readonly number[], options: JustifyOptions): GroupLayout {
  const { width, target, gap } = options
  const rows: Row[] = []
  let top = 0
  let start = 0
  const close = (end: number, stretch: boolean) => {
    const slice = aspects.slice(start, end)
    const sum = slice.reduce((s, a) => s + a, 0)
    const room = width - gap * (slice.length - 1)
    let height: number
    let x: number[]
    let w: number[]
    if (stretch) {
      height = Math.max(1, Math.round(room / sum))
      ;[x, w] = spreadWidths(slice, width, gap)
    } else {
      // Not stretched: the target height, unless that would overflow (a very wide item).
      height = Math.max(1, Math.round(Math.min(target, room / sum)))
      x = []
      w = []
      let edge = 0
      for (const a of slice) {
        const tile = Math.max(1, Math.round(a * height))
        x.push(edge)
        w.push(tile)
        edge += tile + gap
      }
    }
    rows.push({ top, height, start, x, width: w })
    top += height + gap
    start = end
  }
  let sum = 0
  for (let i = 0; i < aspects.length; i += 1) {
    const a = aspects[i] ?? 1
    const count = i - start + 1
    const withIt = (width - gap * (count - 1)) / (sum + a)
    if (withIt > target) {
      sum += a
      continue
    }
    // The row is full: keep this item if that leaves the row nearer the target.
    const without = count > 1 ? (width - gap * (count - 2)) / sum : Number.POSITIVE_INFINITY
    if (count > 1 && without - target < target - withIt) {
      close(i, true)
      sum = a
    } else {
      close(i + 1, true)
      sum = 0
    }
  }
  if (start < aspects.length) close(aspects.length, false)
  return { rows, height: rows.length ? top - gap : 0 }
}

/** A square grid of `columns` columns over `width`. Its rows depend only on the count. */
export function squareGrid(
  count: number,
  options: { width: number; columns: number; gap: number },
): GroupLayout {
  const { width, columns, gap } = options
  const cell = (width - gap * (columns - 1)) / columns
  const size = Math.max(1, Math.round(cell))
  const x: number[] = []
  const w: number[] = []
  for (let c = 0; c < columns; c += 1) {
    const left = Math.round(c * (cell + gap))
    const right = Math.round(c * (cell + gap) + cell)
    x.push(left)
    w.push(Math.max(1, right - left))
  }
  const rows: Row[] = []
  const rowCount = Math.ceil(count / columns)
  for (let r = 0; r < rowCount; r += 1) {
    const n = Math.min(columns, count - r * columns)
    rows.push({
      top: r * (size + gap),
      height: size,
      start: r * columns,
      x: n === columns ? x : x.slice(0, n),
      width: n === columns ? w : w.slice(0, n),
    })
  }
  return { rows, height: rowCount ? rowCount * (size + gap) - gap : 0 }
}

/** Height of a square grid of `count` items, without laying it out. */
export function squareHeight(
  count: number,
  options: { width: number; columns: number; gap: number },
): number {
  const { width, columns, gap } = options
  const size = Math.max(1, Math.round((width - gap * (columns - 1)) / columns))
  const rows = Math.ceil(count / columns)
  return rows ? rows * (size + gap) - gap : 0
}

/**
 * The expected height of justified rows for `count` items of an average
 * aspect ratio, before the items are known.
 */
export function estimateJustified(count: number, average: number, options: JustifyOptions): number {
  if (count <= 0) return 0
  const { width, target, gap } = options
  const perRow = Math.max(1, (width + gap) / (average * target + gap))
  const rows = Math.max(1, Math.ceil(count / perRow))
  return rows * target + (rows - 1) * gap
}

/** The row holding item `index` of a group (binary search over row starts). */
export function rowOf(layout: GroupLayout, index: number): number {
  const rows = layout.rows
  let lo = 0
  let hi = rows.length - 1
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1
    if ((rows[mid]?.start ?? 0) <= index) lo = mid
    else hi = mid - 1
  }
  return lo
}

/** The first row whose bottom is below `y` (binary search). */
export function rowAt(layout: GroupLayout, y: number): number {
  const rows = layout.rows
  let lo = 0
  let hi = rows.length
  while (lo < hi) {
    const mid = (lo + hi) >> 1
    const row = rows[mid]
    if (row && row.top + row.height <= y) lo = mid + 1
    else hi = mid
  }
  return lo
}
