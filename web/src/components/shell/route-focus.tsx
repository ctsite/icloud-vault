import { useEffect, useRef } from 'react'
import { useLocation } from 'react-router'

/**
 * After a navigation inside the app, moves keyboard and screen-reader focus to
 * the new page's main heading (or the main region), the way a page load
 * would. The first load keeps the browser's own focus.
 */
export function useRouteFocus(mainId = 'main'): void {
  const location = useLocation()
  const first = useRef(true)
  // A page that moves within itself (the viewer, item to item) keeps the focus where it is.
  const keep = (location.state as { keepFocus?: boolean } | null)?.keepFocus === true
  useEffect(() => {
    if (first.current) {
      first.current = false
      return
    }
    if (keep) return
    // What had focus when the address changed: anything else focused in the
    // page before the heading is found was put there on purpose (a dialog
    // giving focus back, the person tabbing on), and stays.
    const before = document.activeElement
    // Wait for the lazily loaded page to render its heading.
    let tries = 0
    let frame = 0
    const focus = () => {
      const main = document.getElementById(mainId)
      const heading = main?.querySelector<HTMLElement>('h1')
      if (!heading && tries < 30) {
        tries += 1
        frame = requestAnimationFrame(focus)
        return
      }
      const active = document.activeElement
      const placed =
        active instanceof HTMLElement &&
        active !== before &&
        active !== document.body &&
        active !== main &&
        !!main?.contains(active)
      const target = heading ?? main
      if (target && !placed) {
        if (!target.hasAttribute('tabindex')) target.setAttribute('tabindex', '-1')
        target.focus({ preventScroll: true })
      }
      // A page that puts its own scroll position back (the photo grid on back and forward) marks itself.
      if (main && !main.querySelector('[data-keep-scroll]')) window.scrollTo({ top: 0 })
    }
    frame = requestAnimationFrame(focus)
    return () => cancelAnimationFrame(frame)
  }, [location.pathname, mainId, keep])
}
