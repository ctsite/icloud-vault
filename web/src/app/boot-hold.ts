import { createContext } from 'react'

/**
 * Keeps the boot frame on screen under a layout that draws its bars before
 * its page (LibraryShell): the frame's sheet stays where the page's
 * placeholders will be until the page is drawn, so nothing goes blank in
 * between. SessionGate provides it; without a hold the frame goes as soon
 * as the session's answer is drawn.
 */
export interface BootHold {
  /** Whether the boot frame is on screen (else there is nothing to hold). */
  shown: boolean
  hold: () => void
  release: () => void
}

export const BootHoldContext = createContext<BootHold>({
  shown: false,
  hold: () => undefined,
  release: () => undefined,
})

/** Whether the page can draw now; false while the tab is hidden (no frames are drawn there). */
export function pageVisible(): boolean {
  return typeof document === 'undefined' || document.visibilityState === 'visible'
}

/**
 * Runs `then` once the next frame is drawn, or after `limit` ms if no frame
 * comes first (a hidden tab draws none). Returns a cancel function.
 */
export function afterNextFrame(then: () => void, limit = 100): () => void {
  let done = false
  let timer = 0
  const run = () => {
    if (done) return
    done = true
    window.cancelAnimationFrame(frame)
    window.clearTimeout(fallback)
    then()
  }
  const frame = window.requestAnimationFrame(() => {
    timer = window.setTimeout(run, 0)
  })
  const fallback = window.setTimeout(run, limit)
  return () => {
    done = true
    window.cancelAnimationFrame(frame)
    window.clearTimeout(timer)
    window.clearTimeout(fallback)
  }
}
