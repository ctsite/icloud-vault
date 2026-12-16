/**
 * The notices of a disk running low lead to the overview's storage
 * (`/settings/overview#storage`): the section scrolls into view and its
 * heading takes the focus once it has loaded.
 */
import { useEffect, useRef } from 'react'
import { useLocation } from 'react-router'

/** The id the overview's storage is reached by. */
export const storageAnchor = 'storage'

/**
 * Brings the section into view when the address asks for it, each time it
 * does (also a link to the same page), once `ready`. The heading takes the
 * focus, so keyboard and screen-reader users land where the link said.
 */
export function useScrollToAnchor(anchor: string, ready: boolean) {
  const location = useLocation()
  const done = useRef<string | null>(null)
  const wanted = location.hash === `#${anchor}`
  useEffect(() => {
    if (!wanted || !ready || done.current === location.key) return
    done.current = location.key
    // After the page's own focus and layout settle (the cards above have loaded too).
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => {
        const section = document.getElementById(anchor)
        const heading = section?.querySelector<HTMLElement>('h2')
        section?.scrollIntoView({ block: 'start' })
        if (heading) {
          if (!heading.hasAttribute('tabindex')) heading.setAttribute('tabindex', '-1')
          heading.focus({ preventScroll: true })
        }
      })
    })
    return () => cancelAnimationFrame(frame)
  }, [anchor, wanted, ready, location.key])
  return wanted
}
