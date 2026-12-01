/**
 * The light that sweeps across placeholders while they wait for content
 * (the `sweep` class, src/styles/boot.css): one band for the whole screen,
 * not one per placeholder. Each placeholder draws its part of the band from
 * where it is on the screen (`--sweep-x`, `--sweep-y`), and every part runs
 * on one clock: the clock of the boot frame's light, which started with the
 * page's first paint, so the light goes on unbroken when React draws the
 * same frame again and when the page's own placeholders take over.
 */

const sweepName = 'icv-sweep'

let epoch: number | null = null

function isSweep(animation: Animation): boolean {
  return (
    typeof CSSAnimation !== 'undefined' &&
    animation instanceof CSSAnimation &&
    animation.animationName === sweepName
  )
}

function timelineNow(): number {
  const now = document.timeline.currentTime
  return typeof now === 'number' ? now : 0
}

/**
 * The moment every sweep counts from: the boot frame's, read before React
 * replaces index.html's markup (main.tsx calls this first), else now.
 */
export function sweepEpoch(): number {
  if (epoch !== null) return epoch
  epoch = timelineNow()
  if (typeof document.getAnimations !== 'function') return epoch
  const first = document.getAnimations().find(isSweep)
  if (first) {
    if (typeof first.startTime === 'number') epoch = first.startTime
    else first.startTime = epoch
  }
  return epoch
}

/** Puts every sweep in `root` (and under it) on the common clock. */
export function alignSweeps(root: Element | null): void {
  if (!root || typeof root.getAnimations !== 'function') return
  const start = sweepEpoch()
  for (const animation of root.getAnimations({ subtree: true })) {
    if (isSweep(animation) && animation.startTime !== start) animation.startTime = start
  }
}

/** Tells a placeholder where it is on the screen, so its part of the band lines up. */
export function placeSweep(element: HTMLElement | null): void {
  if (!element) return
  const box = element.getBoundingClientRect()
  element.style.setProperty('--sweep-x', String(Math.round(box.left)))
  element.style.setProperty('--sweep-y', String(Math.round(box.top)))
}
