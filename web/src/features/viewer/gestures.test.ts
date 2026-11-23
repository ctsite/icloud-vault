import { describe, expect, it } from 'vitest'

import { Gestures, type GestureEnvironment, type PointerSample } from './gestures'
import { fit, fitted } from './zoom'

const stage = { width: 400, height: 600 }
const box = fit({ width: 3024, height: 4032 }, stage)

function setup(view = fitted) {
  const env: { current: GestureEnvironment } = { current: { view, box, stage, max: 4 } }
  const gestures = new Gestures(env)
  let t = 1000
  const touch = (id: number, x: number, y: number, after = 16): PointerSample => {
    t += after
    return { id, kind: 'touch', x, y, t }
  }
  return { env, gestures, touch }
}

describe('one finger', () => {
  it('swipes left to the next item and right to the previous', () => {
    const { gestures, touch } = setup()
    gestures.down(touch(1, 100, 0))
    expect(gestures.move(touch(1, 60, 4))).toEqual({ type: 'drag', dx: -40, dy: 4 })
    expect(gestures.up(touch(1, -20, 6, 200))).toEqual({ type: 'swipe', direction: 'left' })
    gestures.down(touch(2, -100, 0))
    gestures.move(touch(2, -40, 0))
    expect(gestures.up(touch(2, 0, 0, 200))).toEqual({ type: 'swipe', direction: 'right' })
  })

  it('takes a short quick flick as a swipe, a short slow drag as nothing', () => {
    const { gestures, touch } = setup()
    gestures.down(touch(1, 0, 0))
    gestures.move(touch(1, -30, 0, 10))
    expect(gestures.up(touch(1, -40, 0, 20))).toEqual({ type: 'swipe', direction: 'left' })
    gestures.down(touch(2, 0, 0))
    gestures.move(touch(2, -30, 0, 200))
    expect(gestures.up(touch(2, -40, 0, 400))).toEqual({ type: 'settle' })
  })

  it('swipes up and down', () => {
    const { gestures, touch } = setup()
    gestures.down(touch(1, 0, 100))
    gestures.move(touch(1, 4, 20))
    expect(gestures.up(touch(1, 6, -10, 150))).toEqual({ type: 'swipe', direction: 'up' })
    gestures.down(touch(2, 0, -100))
    gestures.move(touch(2, 0, -20))
    expect(gestures.up(touch(2, 3, 10, 150))).toEqual({ type: 'swipe', direction: 'down' })
  })

  it('taps, and two quick taps in one place zoom', () => {
    const { gestures, touch } = setup()
    gestures.down(touch(1, 10, 10))
    expect(gestures.up(touch(1, 11, 10, 60))).toEqual({ type: 'tap', at: { x: 11, y: 10 } })
    gestures.down(touch(2, 12, 12, 80))
    expect(gestures.up(touch(2, 12, 12, 60))).toEqual({
      type: 'double-tap',
      at: { x: 12, y: 12 },
    })
    // A third tap starts over.
    gestures.down(touch(3, 12, 12, 80))
    expect(gestures.up(touch(3, 12, 12, 60)).type).toBe('tap')
  })

  it('does not take two taps far apart or slow as a double tap', () => {
    const { gestures, touch } = setup()
    gestures.down(touch(1, 0, 0))
    gestures.up(touch(1, 0, 0))
    gestures.down(touch(2, 120, 0, 50))
    expect(gestures.up(touch(2, 120, 0)).type).toBe('tap')
    gestures.down(touch(3, 120, 0, 600))
    expect(gestures.up(touch(3, 120, 0)).type).toBe('tap')
  })

  it('pans a zoomed photo instead of swiping', () => {
    const { gestures, touch } = setup({ scale: 2, x: 0, y: 0 })
    gestures.down(touch(1, 0, 0))
    expect(gestures.move(touch(1, -60, 30))).toEqual({
      type: 'view',
      view: { scale: 2, x: -60, y: 30 },
    })
    expect(gestures.up(touch(1, -200, 30, 100))).toEqual({ type: 'none' })
  })

  it('lets a mouse drag only a zoomed photo', () => {
    const { gestures, env } = setup()
    gestures.down({ id: 1, kind: 'mouse', x: 0, y: 0, t: 0 })
    expect(gestures.move({ id: 1, kind: 'mouse', x: -200, y: 0, t: 50 })).toEqual({ type: 'none' })
    expect(gestures.up({ id: 1, kind: 'mouse', x: -200, y: 0, t: 60 })).toEqual({ type: 'none' })
    env.current = { ...env.current, view: { scale: 2, x: 0, y: 0 } }
    gestures.down({ id: 2, kind: 'mouse', x: 0, y: 0, t: 100 })
    expect(gestures.move({ id: 2, kind: 'mouse', x: 50, y: 0, t: 120 })).toEqual({
      type: 'view',
      view: { scale: 2, x: 50, y: 0 },
    })
  })

  it('settles a drag the browser cancels', () => {
    const { gestures, touch } = setup()
    gestures.down(touch(1, 0, 0))
    gestures.move(touch(1, -50, 0))
    expect(gestures.cancel({ id: 1 })).toEqual({ type: 'settle' })
    expect(gestures.isActive()).toBe(false)
  })
})

describe('two fingers', () => {
  it('pinches to zoom, then pans with the finger left', () => {
    const { gestures, env, touch } = setup()
    gestures.down(touch(1, -40, 0))
    expect(gestures.down(touch(2, 40, 0))).toEqual({ type: 'none' })
    const out = gestures.move(touch(2, 120, 0))
    expect(out.type).toBe('view')
    if (out.type !== 'view') return
    expect(out.view.scale).toBe(2)
    env.current = { ...env.current, view: out.view }
    expect(gestures.up(touch(2, 120, 0))).toEqual({ type: 'none' })
    expect(gestures.move(touch(1, -10, 0)).type).toBe('view')
    gestures.up(touch(1, -10, 0))
    expect(gestures.isActive()).toBe(false)
  })

  it('stops a swipe when a second finger comes', () => {
    const { gestures, touch } = setup()
    gestures.down(touch(1, 0, 0))
    gestures.move(touch(1, -50, 0))
    expect(gestures.down(touch(2, 50, 0))).toEqual({ type: 'settle' })
    gestures.up(touch(2, 50, 0))
    gestures.up(touch(1, -50, 0))
    expect(gestures.isActive()).toBe(false)
  })

  it('snaps to fitted when the fingers lift near it', () => {
    const { gestures, env, touch } = setup()
    env.current = { ...env.current, view: { scale: 1.03, x: 4, y: 0 } }
    gestures.down(touch(1, -40, 0))
    gestures.down(touch(2, 40, 0))
    expect(gestures.up(touch(1, -40, 0))).toEqual({ type: 'view', view: fitted })
    // The finger left does nothing more.
    expect(gestures.move(touch(2, 90, 0))).toEqual({ type: 'none' })
    expect(gestures.up(touch(2, 90, 0))).toEqual({ type: 'none' })
    expect(gestures.isActive()).toBe(false)
  })
})
