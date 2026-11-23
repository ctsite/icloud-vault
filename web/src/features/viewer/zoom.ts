/**
 * Zoom and pan of the photo on the stage. Pure maths, so it can be tested:
 * the photo is fitted into the stage (contain), then scaled about its centre
 * and moved. Points are measured from the stage's centre.
 */

export interface Size {
  width: number
  height: number
}

export interface Point {
  x: number
  y: number
}

/** How the fitted photo is shown: scaled (1 = fitted) and moved from the centre, in pixels. */
export interface View {
  scale: number
  x: number
  y: number
}

export const fitted: View = { scale: 1, x: 0, y: 0 }

/** The photo's size when it fits the stage, keeping its aspect ratio (never larger than the stage). */
export function fit(content: Size, stage: Size): Size {
  if (content.width <= 0 || content.height <= 0 || stage.width <= 0 || stage.height <= 0) {
    return { width: 0, height: 0 }
  }
  const ratio = Math.min(stage.width / content.width, stage.height / content.height)
  return { width: content.width * ratio, height: content.height * ratio }
}

/**
 * How far in one can zoom: to twice the photo's own pixels (at least 3×,
 * at most 8× the fitted size).
 */
export function maxScale(natural: Size, box: Size): number {
  if (box.width <= 0) return 3
  return Math.min(8, Math.max(3, (natural.width / box.width) * 2))
}

const clampTo = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value))

/**
 * Keeps a view in bounds: the scale between fitted and the maximum, and the
 * photo covering the stage where it is larger than it (centred where not).
 */
export function clampView(view: View, box: Size, stage: Size, max: number): View {
  const scale = clampTo(view.scale, 1, max)
  const roomX = Math.max(0, (box.width * scale - stage.width) / 2)
  const roomY = Math.max(0, (box.height * scale - stage.height) / 2)
  return {
    scale,
    x: clampTo(view.x, -roomX, roomX) || 0,
    y: clampTo(view.y, -roomY, roomY) || 0,
  }
}

/** Scales by a factor, keeping the photo's point under `at` where it is. */
export function zoomAt(
  view: View,
  factor: number,
  at: Point,
  box: Size,
  stage: Size,
  max: number,
): View {
  const scale = clampTo(view.scale * factor, 1, max)
  const k = scale / view.scale
  return clampView(
    { scale, x: at.x - (at.x - view.x) * k, y: at.y - (at.y - view.y) * k },
    box,
    stage,
    max,
  )
}

/** The zoom factor of one wheel event: smooth for touchpads, about 10% a notch for mice. */
export function wheelFactor(deltaY: number, deltaMode: number): number {
  const pixels = deltaMode === 1 ? deltaY * 16 : deltaMode === 2 ? deltaY * 400 : deltaY
  return Math.exp(-clampTo(pixels, -100, 100) * 0.002)
}

/** Double-click or double-tap: in to 2.5× at the point, or back to fitted. */
export function toggleZoom(view: View, at: Point, box: Size, stage: Size, max: number): View {
  if (view.scale > 1.01) return fitted
  return zoomAt(view, Math.min(2.5, max), at, box, stage, max)
}

/** Moves a zoomed view by the pointer's travel since the gesture started. */
export function pan(
  start: View,
  dx: number,
  dy: number,
  box: Size,
  stage: Size,
  max: number,
): View {
  return clampView({ scale: start.scale, x: start.x + dx, y: start.y + dy }, box, stage, max)
}

const distance = (a: Point, b: Point) => Math.hypot(a.x - b.x, a.y - b.y)
const middle = (a: Point, b: Point): Point => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 })

/**
 * Two fingers: the scale follows their distance, and the photo's point that
 * was between them at the start stays between them.
 */
export function pinch(
  start: View,
  from: [Point, Point],
  to: [Point, Point],
  box: Size,
  stage: Size,
  max: number,
): View {
  const before = distance(from[0], from[1])
  if (before < 1) return start
  const scale = clampTo((start.scale * distance(to[0], to[1])) / before, 1, max)
  const m0 = middle(from[0], from[1])
  const m1 = middle(to[0], to[1])
  // The photo's point under the first middle, in unscaled pixels from its centre.
  const px = (m0.x - start.x) / start.scale
  const py = (m0.y - start.y) / start.scale
  return clampView({ scale, x: m1.x - px * scale, y: m1.y - py * scale }, box, stage, max)
}

/** Keyboard zoom: a step in or out about the centre. */
export function stepZoom(view: View, direction: 1 | -1, box: Size, stage: Size, max: number): View {
  return zoomAt(view, direction > 0 ? 1.5 : 1 / 1.5, { x: 0, y: 0 }, box, stage, max)
}

/**
 * Where a box given in fractions of the photo (from its top left) lies, as
 * percentages of the shown photo, for overlays.
 */
export function boxStyle(box: { x: number; y: number; width: number; height: number }): {
  left: string
  top: string
  width: string
  height: string
} {
  const pct = (n: number) => `${(clampTo(n, 0, 1) * 100).toFixed(2)}%`
  return { left: pct(box.x), top: pct(box.y), width: pct(box.width), height: pct(box.height) }
}

/** The preview width to ask for: the smallest that covers the shown size. */
export function pickWidth(widths: readonly number[], needed: number): number {
  const sorted = [...widths].sort((a, b) => a - b)
  return sorted.find((w) => w >= needed) ?? sorted.at(-1) ?? 1280
}
