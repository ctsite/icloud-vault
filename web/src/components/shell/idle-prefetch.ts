import { useQueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'

/** The pages people open next from the photo pages, loaded ahead while nothing else is. */
const nextPages = [
  () => import('@/features/viewer/viewer-page'),
  () => import('@/features/photos/albums-page'),
  () => import('@/features/photos/album-page'),
  () => import('@/features/photos/search-page'),
]

/** How long nothing may load before the page counts as settled. */
const settle = 1000

let started = false

/**
 * Once the first photo page has settled (no query has loaded for a second),
 * loads the code of the viewer, the albums and the search while the browser
 * is idle, so opening them does not wait for it. Once per page load.
 */
export function useIdlePrefetch(): void {
  const client = useQueryClient()
  useEffect(() => {
    if (started) return
    let timer = 0
    const check = () => {
      window.clearTimeout(timer)
      if (started || client.isFetching() > 0) return
      timer = window.setTimeout(() => {
        if (started || client.isFetching() > 0) return
        started = true
        unsubscribe()
        const load = () => {
          // Offline, the requests would only fail: once back online.
          if (!navigator.onLine) {
            window.addEventListener('online', load, { once: true })
            return
          }
          for (const page of nextPages) void page().catch(() => undefined)
        }
        // Safari before 18.4 has no requestIdleCallback.
        if (typeof window.requestIdleCallback === 'function') {
          window.requestIdleCallback(load, { timeout: 5000 })
        } else window.setTimeout(load, 200)
      }, settle)
    }
    const unsubscribe = client.getQueryCache().subscribe(check)
    check()
    return () => {
      window.clearTimeout(timer)
      unsubscribe()
    }
  }, [client])
}
