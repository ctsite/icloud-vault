/**
 * Where the viewer goes when it closes and there is no page of this site to
 * go back to (it was opened from a link): the page that shows its list.
 */
import type { ListSource } from '@/features/library/list-source'
import { albumsListPage } from '@/features/photos/list-page'

export function listHref(source: ListSource): string {
  const { area, order } = source.params
  if (area === 'trash') return '/trash'
  if (area === 'hidden') return '/hidden'
  if (order === 'left') return '/left-icloud'
  // An album, the shared library, a smart album or a search.
  return albumsListPage(source.params) ?? '/'
}

/** Whether the browser's previous entry is a page of this site (the router counts them). */
export function canGoBack(): boolean {
  const state = window.history.state as { idx?: unknown } | null
  return typeof state?.idx === 'number' && state.idx > 0
}
