import { createContext } from 'react'

/**
 * Keeps the boot frame on screen under a layout that draws its bars before
 * its page (LibraryShell): the frame's sheet stays where the page's
 * placeholders will be until the page is drawn, so nothing goes blank in
 * between. SessionGate provides it; without a hold the frame goes as soon
 * as the session's answer is drawn.
 */
export interface BootHold {
  hold: () => void
  release: () => void
}

export const BootHoldContext = createContext<BootHold>({
  hold: () => undefined,
  release: () => undefined,
})
