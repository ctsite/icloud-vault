import { useEffect, useRef } from 'react'

/**
 * A new step is like a new page: keyboard and screen-reader focus go to its
 * heading. The first step keeps the focus the page load or navigation gave.
 */
export function useStepFocus(key: string): void {
  const previous = useRef(key)
  useEffect(() => {
    if (previous.current === key) return undefined
    previous.current = key
    // After the new step has rendered.
    const frame = requestAnimationFrame(() => {
      const main = document.getElementById('main')
      // A step that put focus on its first field (the code boxes) keeps it.
      const active = document.activeElement
      if (main && active instanceof HTMLInputElement && main.contains(active)) return
      const heading = main?.querySelector<HTMLElement>('h1')
      if (!heading) return
      heading.setAttribute('tabindex', '-1')
      heading.focus({ preventScroll: true })
      window.scrollTo({ top: 0 })
    })
    return () => cancelAnimationFrame(frame)
  }, [key])
}
