/**
 * A list of the library, as the grids, the viewer and the URL name it: the
 * query parameters of `GET /library/buckets` and `GET /library/assets`
 * (filters, area, order; an album or a search add theirs). The viewer gets
 * it as `?in=` and pages around the item it shows.
 */
import type { AssetSummary, ListOrder } from '@/api/types'

export interface ListSource {
  /** Endpoint parameters, without paging (`after`, `before`, `around`, `limit`, `granularity`). */
  params: Readonly<Record<string, string>>
}

type ParamValue = string | number | boolean | readonly string[] | null | undefined

const paging = new Set(['after', 'before', 'around', 'limit', 'granularity'])

/**
 * A list from parameters: empty values dropped, lists joined with commas.
 * Lists by removal or by leaving iCloud carry the browser's offset from UTC
 * (`utcOffset`, minutes east), so their days are the browser's, not the
 * server's (docs/api/library.md).
 */
export function listSource(params: Record<string, ParamValue> = {}): ListSource {
  const out: Record<string, string> = {}
  for (const [name, value] of Object.entries(params)) {
    if (value === undefined || value === null || value === '' || paging.has(name)) continue
    if (Array.isArray(value)) {
      if (value.length) out[name] = [...(value as readonly string[])].sort().join(',')
    } else out[name] = String(value)
  }
  const order = out.order ?? (out.area === 'trash' ? 'removed' : undefined)
  if ((order === 'removed' || order === 'left') && out.utcOffset === undefined) {
    out.utcOffset = String(-new Date().getTimezoneOffset())
  }
  return { params: out }
}

/** The canonical text of a list (sorted parameters): its identity in caches and URLs. */
export function sourceKey(source: ListSource): string {
  return new URLSearchParams(
    Object.entries(source.params).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)),
  ).toString()
}

/** The list named by `?in=` (the timeline when absent). */
export function sourceFromKey(key: string | null): ListSource {
  return listSource(Object.fromEntries(new URLSearchParams(key ?? '')))
}

/** The viewer's address for an item of a list. */
export function viewerHref(id: string, source: ListSource): string {
  const key = sourceKey(source)
  return `/photo/${encodeURIComponent(id)}${key ? `?in=${encodeURIComponent(key)}` : ''}`
}

/** The list's order (capture time unless it says otherwise; the trash by removal). */
export function sourceOrder(source: ListSource): ListOrder {
  const order = source.params.order
  if (order === 'removed' || order === 'left' || order === 'taken') return order
  return source.params.area === 'trash' ? 'removed' : 'taken'
}

/** The local day an item is grouped under in a list of this order. */
export function orderDay(item: AssetSummary, order: ListOrder): string {
  if (order === 'removed' && item.trashedAt) return localDay(item.trashedAt)
  if (order === 'left' && item.leftIcloudAt) return localDay(item.leftIcloudAt)
  return item.day
}

function localDay(iso: string): string {
  const date = new Date(iso)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
}

const viewedKey = 'icloud-vault.last-viewed'

/** Remembers the item the viewer showed last in a list, so the grid can bring it into view on return. */
export function rememberViewed(source: ListSource, id: string): void {
  try {
    window.sessionStorage.setItem(viewedKey, JSON.stringify({ list: sourceKey(source), id }))
  } catch {
    // Storage may be unavailable; the grid then keeps its own position.
  }
}

/** The item the viewer showed last in this list, if any. */
export function lastViewed(source: ListSource): string | null {
  try {
    const saved = JSON.parse(window.sessionStorage.getItem(viewedKey) ?? 'null') as {
      list: string
      id: string
    } | null
    return saved?.list === sourceKey(source) ? saved.id : null
  } catch {
    return null
  }
}
