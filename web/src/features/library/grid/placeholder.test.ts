import { describe, expect, it } from 'vitest'

import { estimateJustified, squareHeight } from './layout'
import type { Metrics } from './model'
import { placeholderShape, placeholderStyle } from './placeholder'

const rows = { target: 172, gap: 3 }
const cells = { columns: 4, gap: 2 }
const desktop: Metrics = {
  width: 1312,
  tiles: { kind: 'justified', ...rows },
  header: 44,
  spacing: 16,
}
const phone: Metrics = { width: 390, tiles: { kind: 'square', ...cells }, header: 44, spacing: 4 }

describe('a group’s placeholder', () => {
  it('cuts a desktop row into tiles of the list’s average shape', () => {
    const shape = placeholderShape(
      desktop,
      40,
      estimateJustified(40, 1.25, { ...rows, width: 1312 }),
      1.25,
    )
    expect(shape.columns).toBe(6)
    expect(shape.cell * 6 + 3 * 5).toBeCloseTo(1312)
    expect(shape.row).toBe(172)
  })

  it('draws only as many tiles as a short day has', () => {
    const body = estimateJustified(3, 1.25, { ...rows, width: 1312 })
    const shape = placeholderShape(desktop, 3, body, 1.25)
    expect(shape.lastTop).toBe(0)
    expect(shape.lastWidth).toBeCloseTo(3 * shape.cell + 2 * 3)
    expect(placeholderStyle(shape, 1312).clipPath).toBe(
      `polygon(0 0, 100% 0, 100% 0px, ${shape.lastWidth}px 0px, ${shape.lastWidth}px 100%, 0 100%)`,
    )
  })

  it('leaves a full last row whole', () => {
    const shape = placeholderShape(desktop, 12, 172 * 2 + 3, 1.25)
    expect(shape.lastTop).toBe(175)
    expect(placeholderStyle(shape, 1312).clipPath).toBeUndefined()
  })

  it('follows the height the group already has (remembered from an earlier visit)', () => {
    const shape = placeholderShape(desktop, 14, 172 * 3 + 6, 1.25)
    expect(shape.lastTop).toBe(2 * 175)
    // 14 items over three rows of six: two on the last.
    expect(shape.lastWidth).toBeCloseTo(2 * shape.cell + 3)
  })

  it('draws a phone’s square cells, the last row as long as its items', () => {
    const shape = placeholderShape(phone, 10, squareHeight(10, { ...cells, width: 390 }), 1)
    expect(shape.columns).toBe(4)
    expect(shape.row).toBe(96)
    expect(shape.lastTop).toBe(2 * 98)
    expect(shape.lastWidth).toBeCloseTo(2 * shape.cell + 2)
  })

  it('paints with the tokens only', () => {
    const style = placeholderStyle(placeholderShape(phone, 8, 194, 1), 390)
    expect(String(style.backgroundImage)).toContain('var(--muted)')
    expect(String(style.backgroundImage)).toContain('var(--background)')
    expect(String(style.backgroundImage)).not.toMatch(/#[0-9a-f]{3,6}/i)
  })
})
