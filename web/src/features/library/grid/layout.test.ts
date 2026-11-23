import { describe, expect, it } from 'vitest'

import {
  aspectOf,
  estimateJustified,
  justify,
  rowAt,
  rowOf,
  squareGrid,
  squareHeight,
} from './layout'

const options = { width: 1000, target: 200, gap: 4 }

/** The right edge of a row's last tile. */
function rowEnd(x: number[], w: number[]): number {
  return (x.at(-1) ?? 0) + (w.at(-1) ?? 0)
}

describe('justified rows', () => {
  it('fill the width exactly, in whole pixels, with the gap between tiles', () => {
    const aspects = [1.5, 0.75, 1.33, 1, 1.78, 0.46, 1.5, 1.33, 0.75, 1, 2, 1.5]
    const { rows } = justify(aspects, options)
    for (const row of rows.slice(0, -1)) {
      expect(rowEnd(row.x, row.width)).toBe(1000)
      row.x.forEach((x, i) => {
        expect(Number.isInteger(x)).toBe(true)
        if (i > 0) expect(x).toBe((row.x[i - 1] ?? 0) + (row.width[i - 1] ?? 0) + 4)
      })
    }
  })

  it('keep rows near the target height, and keep each tile near its aspect ratio', () => {
    const aspects = Array.from({ length: 200 }, (_, i) => [1.33, 0.75, 1.5, 1, 1.78][i % 5] ?? 1)
    const { rows } = justify(aspects, options)
    for (const row of rows.slice(0, -1)) {
      expect(row.height).toBeGreaterThan(200 * 0.7)
      expect(row.height).toBeLessThan(200 * 1.45)
      row.width.forEach((w, k) => {
        const a = aspects[row.start + k] ?? 1
        expect(Math.abs(w / row.height - a)).toBeLessThan(0.05)
      })
    }
  })

  it('leave the last row at the target height, not stretched', () => {
    const aspects = [1.5, 1.5, 1.5, 1, 1]
    const { rows } = justify(aspects, options)
    const last = rows.at(-1)
    expect(rows.length).toBeGreaterThan(1)
    expect(last?.height).toBe(200)
    expect(rowEnd(last?.x ?? [], last?.width ?? [])).toBeLessThan(1000)
    expect(last?.width).toEqual(aspects.slice(last?.start).map((a) => a * 200))
  })

  it('stack rows with the gap between them, and add up to the group height', () => {
    const layout = justify(
      Array.from({ length: 40 }, () => 1.33),
      options,
    )
    layout.rows.forEach((row, i) => {
      if (i > 0) {
        const above = layout.rows[i - 1]
        expect(row.top).toBe((above?.top ?? 0) + (above?.height ?? 0) + 4)
      }
    })
    const last = layout.rows.at(-1)
    expect(layout.height).toBe((last?.top ?? 0) + (last?.height ?? 0))
  })

  it('give a very wide panorama a row of its own, as wide as the grid', () => {
    const { rows } = justify([8], options)
    expect(rows).toHaveLength(1)
    expect(rows[0]?.width[0]).toBeLessThanOrEqual(1000)
    expect(rows[0]?.height).toBe(125)
  })

  it('cover every item once, in order', () => {
    const aspects = Array.from({ length: 77 }, (_, i) => 0.5 + (i % 7) * 0.25)
    const { rows } = justify(aspects, options)
    let next = 0
    for (const row of rows) {
      expect(row.start).toBe(next)
      next += row.x.length
    }
    expect(next).toBe(77)
  })

  it('is empty for no items', () => {
    expect(justify([], options)).toEqual({ rows: [], height: 0 })
  })

  it('clamp odd sizes to a sensible aspect ratio', () => {
    expect(aspectOf(0, 100)).toBe(1)
    expect(aspectOf(100, 0)).toBe(1)
    expect(aspectOf(4000, 100)).toBe(8)
    expect(aspectOf(100, 4000)).toBe(0.25)
  })
})

describe('square grids', () => {
  it('give every cell the same whole-pixel size, edge to edge', () => {
    const layout = squareGrid(10, { width: 390, columns: 4, gap: 2 })
    expect(layout.rows).toHaveLength(3)
    const row = layout.rows[0]
    expect(row?.x).toEqual([0, 98, 196, 294])
    expect(rowEnd(row?.x ?? [], row?.width ?? [])).toBe(390)
    expect(layout.rows[2]?.x).toHaveLength(2)
    expect(layout.height).toBe(squareHeight(10, { width: 390, columns: 4, gap: 2 }))
  })

  it('know their height from the count alone', () => {
    expect(squareHeight(0, { width: 390, columns: 4, gap: 2 })).toBe(0)
    expect(squareHeight(4, { width: 390, columns: 4, gap: 2 })).toBe(96)
    expect(squareHeight(5, { width: 390, columns: 4, gap: 2 })).toBe(96 + 2 + 96)
  })
})

describe('estimates and lookups', () => {
  it('estimate justified rows close to the real height for typical items', () => {
    const aspects = Array.from({ length: 300 }, (_, i) => [1.33, 0.75, 1.33, 1.78, 1][i % 5] ?? 1)
    const average = aspects.reduce((s, a) => s + a, 0) / aspects.length
    const real = justify(aspects, options).height
    const estimate = estimateJustified(300, average, options)
    expect(Math.abs(estimate - real) / real).toBeLessThan(0.15)
  })

  it('find the row of an item and the row at a height', () => {
    const layout = squareGrid(20, { width: 400, columns: 4, gap: 0 })
    expect(rowOf(layout, 0)).toBe(0)
    expect(rowOf(layout, 7)).toBe(1)
    expect(rowOf(layout, 19)).toBe(4)
    expect(rowAt(layout, 0)).toBe(0)
    expect(rowAt(layout, 150)).toBe(1)
    expect(rowAt(layout, 99_999)).toBe(5)
  })
})
