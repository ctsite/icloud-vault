import { describe, expect, it } from 'vitest'

import {
  boxStyle,
  clampView,
  fit,
  fitted,
  maxScale,
  pan,
  pickWidth,
  pinch,
  stepZoom,
  toggleZoom,
  wheelFactor,
  zoomAt,
} from './zoom'

const stage = { width: 1000, height: 800 }
const box = fit({ width: 4032, height: 3024 }, stage) // 1000 × 750

describe('fitting', () => {
  it('fits by the tighter side and keeps the aspect ratio', () => {
    expect(box).toEqual({ width: 1000, height: 750 })
    expect(fit({ width: 1080, height: 1920 }, stage)).toEqual({ width: 450, height: 800 })
    expect(fit({ width: 0, height: 10 }, stage)).toEqual({ width: 0, height: 0 })
  })

  it('zooms in to twice the photo pixels, between 3× and 8×', () => {
    expect(maxScale({ width: 4032, height: 3024 }, box)).toBeCloseTo(8)
    expect(maxScale({ width: 1170, height: 2532 }, fit({ width: 1170, height: 2532 }, stage))).toBe(
      Math.min(8, Math.max(3, (1170 / ((800 * 1170) / 2532)) * 2)),
    )
    expect(maxScale({ width: 800, height: 600 }, { width: 800, height: 600 })).toBe(3)
  })
})

describe('keeping in bounds', () => {
  it('never shrinks below fitted nor zooms past the maximum', () => {
    expect(clampView({ scale: 0.5, x: 30, y: 30 }, box, stage, 4)).toEqual(fitted)
    expect(clampView({ scale: 9, x: 0, y: 0 }, box, stage, 4).scale).toBe(4)
  })

  it('lets a zoomed photo move only as far as its edges', () => {
    // At 2×: 2000 × 1500 on a 1000 × 800 stage, 500 px of room left and right, 350 up and down.
    expect(clampView({ scale: 2, x: 900, y: -900 }, box, stage, 4)).toEqual({
      scale: 2,
      x: 500,
      y: -350,
    })
  })

  it('keeps a side smaller than the stage centred', () => {
    const tall = fit({ width: 1080, height: 1920 }, stage) // 450 × 800
    // At 2×: 900 wide, still narrower than the stage.
    expect(clampView({ scale: 2, x: 120, y: 0 }, tall, stage, 4).x).toBe(0)
  })
})

describe('zooming about a point', () => {
  it('keeps the photo point under the pointer in place', () => {
    const at = { x: 200, y: -100 }
    const view = zoomAt(fitted, 2, at, box, stage, 4)
    expect(view.scale).toBe(2)
    // The photo point under `at` was (200, -100) from its centre; at 2× it lands at 2 × that + the shift.
    expect(view.x + 200 * 2).toBeCloseTo(at.x)
    expect(view.y - 100 * 2).toBeCloseTo(at.y)
  })

  it('zooms out to fitted and centres again', () => {
    const zoomed = zoomAt(fitted, 3, { x: 300, y: 200 }, box, stage, 4)
    expect(zoomAt(zoomed, 1 / 3, { x: 0, y: 0 }, box, stage, 4)).toEqual(fitted)
  })

  it('reads the wheel: down zooms out, up zooms in, lines count more than pixels', () => {
    expect(wheelFactor(100, 0)).toBeLessThan(1)
    expect(wheelFactor(-100, 0)).toBeGreaterThan(1)
    expect(wheelFactor(-3, 1)).toBeGreaterThan(wheelFactor(-3, 0))
    // A huge jump is capped.
    expect(wheelFactor(-5000, 0)).toBeCloseTo(wheelFactor(-100, 0))
  })

  it('toggles between fitted and 2.5× on a double-click', () => {
    const at = { x: -100, y: 50 }
    const zoomed = toggleZoom(fitted, at, box, stage, 4)
    expect(zoomed.scale).toBe(2.5)
    expect(toggleZoom(zoomed, at, box, stage, 4)).toEqual(fitted)
  })

  it('steps with the keys about the centre', () => {
    const inOnce = stepZoom(fitted, 1, box, stage, 4)
    expect(inOnce).toEqual({ scale: 1.5, x: 0, y: 0 })
    expect(stepZoom(inOnce, -1, box, stage, 4)).toEqual(fitted)
  })
})

describe('panning and pinching', () => {
  it('pans by the pointer travel, within bounds', () => {
    const start = { scale: 2, x: 0, y: 0 }
    expect(pan(start, 120, -40, box, stage, 4)).toEqual({ scale: 2, x: 120, y: -40 })
    expect(pan(start, 2000, 0, box, stage, 4).x).toBe(500)
  })

  it('scales with the fingers and keeps the point between them under them', () => {
    const from: [{ x: number; y: number }, { x: number; y: number }] = [
      { x: -50, y: 0 },
      { x: 50, y: 0 },
    ]
    const to: typeof from = [
      { x: -100, y: 20 },
      { x: 100, y: 20 },
    ]
    const view = pinch(fitted, from, to, box, stage, 4)
    expect(view.scale).toBe(2)
    // The photo's centre was between the fingers; it follows their middle (0, 20).
    expect(view.x).toBeCloseTo(0)
    expect(view.y).toBeCloseTo(20)
    // Pinching in past fitted stops at fitted.
    expect(pinch(fitted, to, from, box, stage, 4)).toEqual(fitted)
  })
})

describe('previews and overlays', () => {
  it('asks for the smallest preview that covers the shown size', () => {
    expect(pickWidth([640, 1280, 2048], 900)).toBe(1280)
    expect(pickWidth([2048, 640, 1280], 600)).toBe(640)
    expect(pickWidth([640, 1280, 2048], 5000)).toBe(2048)
  })

  it('places boxes in percentages of the photo', () => {
    expect(boxStyle({ x: 0.25, y: 0.1, width: 0.5, height: 1.2 })).toEqual({
      left: '25.00%',
      top: '10.00%',
      width: '50.00%',
      height: '100.00%',
    })
  })
})
