/**
 * The stage's pointer gestures as a small state machine, apart from the DOM
 * so it can be tested: one finger swipes (or pans a zoomed photo), two
 * fingers pinch, two quick taps zoom; a mouse drags a zoomed photo. Points
 * are measured from the stage's centre.
 */
import { fitted, pan, pinch, type Point, type Size, type View } from './zoom'

export type PointerKind = 'mouse' | 'touch' | 'pen'

export interface PointerSample extends Point {
  id: number
  kind: PointerKind
  /** Milliseconds (the event's time stamp). */
  t: number
}

export type SwipeDirection = 'left' | 'right' | 'up' | 'down'

export type GestureResult =
  | { type: 'none' }
  /** A new zoom or position. */
  | { type: 'view'; view: View }
  /** A finger is dragging the photo of a swipe (to follow it on screen). */
  | { type: 'drag'; dx: number; dy: number }
  /** A drag ended without a swipe: put the photo back. */
  | { type: 'settle' }
  | { type: 'swipe'; direction: SwipeDirection }
  | { type: 'tap'; at: Point }
  | { type: 'double-tap'; at: Point }

export interface GestureEnvironment {
  view: View
  box: Size
  stage: Size
  max: number
}

/** Travel before a touch counts as a drag rather than a tap. */
export const slop = 10
/** Travel that makes a drag a swipe. */
export const swipeDistance = 60
const flickDistance = 24
const flickSpeed = 0.45 // px per ms
const doubleTapMs = 320
const doubleTapRadius = 32

type Mode = 'idle' | 'pending' | 'pan' | 'swipe' | 'pinch'

export class Gestures {
  private readonly pointers = new Map<number, PointerSample>()
  private mode: Mode = 'idle'
  private origin: PointerSample | null = null
  private startView: View = fitted
  private pinchFrom: [Point, Point] | null = null
  private lastTap: PointerSample | null = null
  private readonly source: { readonly current: GestureEnvironment }

  /** `source.current` is read at each event (a React ref, say). */
  constructor(source: { readonly current: GestureEnvironment }) {
    this.source = source
  }

  private env(): GestureEnvironment {
    return this.source.current
  }

  /** Whether a finger or the mouse is down. */
  isActive(): boolean {
    return this.pointers.size > 0
  }

  /** Whether the current touch has moved (so it is not a press-and-hold). */
  get moving(): boolean {
    return this.mode !== 'pending' && this.mode !== 'idle'
  }

  down(p: PointerSample): GestureResult {
    this.pointers.set(p.id, p)
    const env = this.env()
    if (this.pointers.size === 2 && p.kind === 'touch') {
      const [a, b] = [...this.pointers.values()]
      const wasSwiping = this.mode === 'swipe'
      this.mode = 'pinch'
      this.startView = env.view
      this.pinchFrom = [a as Point, b as Point]
      this.lastTap = null
      return wasSwiping ? { type: 'settle' } : { type: 'none' }
    }
    if (this.pointers.size > 1) return { type: 'none' }
    this.origin = p
    this.startView = env.view
    if (env.view.scale > 1.01) this.mode = 'pan'
    else this.mode = p.kind === 'mouse' ? 'idle' : 'pending'
    return { type: 'none' }
  }

  move(p: PointerSample): GestureResult {
    if (!this.pointers.has(p.id)) return { type: 'none' }
    this.pointers.set(p.id, p)
    const env = this.env()
    if (this.mode === 'pinch' && this.pinchFrom && this.pointers.size >= 2) {
      const [a, b] = [...this.pointers.values()]
      return {
        type: 'view',
        view: pinch(
          this.startView,
          this.pinchFrom,
          [a as Point, b as Point],
          env.box,
          env.stage,
          env.max,
        ),
      }
    }
    const origin = this.origin
    if (origin?.id !== p.id) return { type: 'none' }
    const dx = p.x - origin.x
    const dy = p.y - origin.y
    if (this.mode === 'pan') {
      return { type: 'view', view: pan(this.startView, dx, dy, env.box, env.stage, env.max) }
    }
    if (this.mode === 'pending' && Math.hypot(dx, dy) > slop) this.mode = 'swipe'
    if (this.mode === 'swipe') return { type: 'drag', dx, dy }
    return { type: 'none' }
  }

  up(p: PointerSample): GestureResult {
    if (!this.pointers.has(p.id)) return { type: 'none' }
    this.pointers.delete(p.id)
    const env = this.env()
    if (this.mode === 'pinch') {
      // Let go near fitted: back to fitted.
      const snap = env.view.scale < 1.05
      const [rest] = [...this.pointers.values()]
      if (rest && !snap && env.view.scale > 1.01) {
        // One finger left on a zoomed photo: it pans from here.
        this.origin = rest
        this.startView = env.view
        this.mode = 'pan'
      } else {
        this.mode = 'idle'
        this.origin = null
        this.pinchFrom = null
      }
      return snap ? { type: 'view', view: fitted } : { type: 'none' }
    }
    const origin = this.origin
    const mode = this.mode
    if (this.pointers.size === 0) this.reset()
    if (origin?.id !== p.id) return { type: 'none' }
    const dx = p.x - origin.x
    const dy = p.y - origin.y
    if (mode === 'swipe') {
      const speed = Math.hypot(dx, dy) / Math.max(1, p.t - origin.t)
      const far = (d: number) =>
        Math.abs(d) > swipeDistance || (Math.abs(d) > flickDistance && speed > flickSpeed)
      if (Math.abs(dx) > Math.abs(dy) * 1.2 && far(dx)) {
        return { type: 'swipe', direction: dx < 0 ? 'left' : 'right' }
      }
      if (Math.abs(dy) > Math.abs(dx) * 1.2 && far(dy)) {
        return { type: 'swipe', direction: dy < 0 ? 'up' : 'down' }
      }
      return { type: 'settle' }
    }
    if (mode === 'pending') {
      const at = { x: p.x, y: p.y }
      const last = this.lastTap
      if (
        last &&
        p.t - last.t < doubleTapMs &&
        Math.hypot(p.x - last.x, p.y - last.y) < doubleTapRadius
      ) {
        this.lastTap = null
        return { type: 'double-tap', at }
      }
      this.lastTap = p
      return { type: 'tap', at }
    }
    return { type: 'none' }
  }

  /** The browser took the pointer away (a system gesture, a scroll): forget it. */
  cancel(p: Pick<PointerSample, 'id'>): GestureResult {
    if (!this.pointers.delete(p.id)) return { type: 'none' }
    const swiping = this.mode === 'swipe'
    if (this.pointers.size === 0) this.reset()
    return swiping ? { type: 'settle' } : { type: 'none' }
  }

  private reset(): void {
    this.mode = 'idle'
    this.origin = null
    this.pinchFrom = null
  }
}
