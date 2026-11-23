/**
 * Where the viewer goes when it closes and there is no page of this site to
 * go back to (it was opened from a link): the page that shows its list.
 */
import type { ListSource } from '@/features/library/list-source'

export function listHref(source: ListSource): string {
  const { area, order, album, smart } = source.params
  if (area === 'trash') return '/trash'
  if (area === 'hidden') return '/hidden'
  if (order === 'left') return '/left-icloud'
  if (album) return `/albums/${encodeURIComponent(album)}`
  if (smart) return `/albums/smart/${encodeURIComponent(smart)}`
  return '/'
}

/** Whether the browser's previous entry is a page of this site (the router counts them). */
export function canGoBack(): boolean {
  const state = window.history.state as { idx?: unknown } | null
  return typeof state?.idx === 'number' && state.idx > 0
}
