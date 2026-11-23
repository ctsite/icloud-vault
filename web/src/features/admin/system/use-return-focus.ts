import { useEffect, useLayoutEffect, useRef } from 'react'

/**
 * Gives focus back to what had it before a dialog opened, once the dialog
 * closes. The dialogs here are opened from state rather than a Radix
 * trigger, so Radix has nothing to return focus to and would leave it on
 * the page's body.
 */
export function useReturnFocus(open: boolean): void {
  const before = useRef<HTMLElement | null>(null)
  // Before the dialog moves focus into itself.
  useLayoutEffect(() => {
    if (open && document.activeElement instanceof HTMLElement)
      before.current = document.activeElement
  }, [open])
  // After the dialog has let go of it (Radix gives it up in a timer of its own).
  useEffect(() => {
    if (open) return undefined
    const element = before.current
    if (!element) return undefined
    const timer = window.setTimeout(() => {
      before.current = null
      if (element.isConnected) element.focus()
    }, 0)
    return () => window.clearTimeout(timer)
  }, [open])
}
