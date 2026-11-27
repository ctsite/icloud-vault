/**
 * Downloads (docs/api/viewer.md): an item's original, its versions, all of
 * its files in one archive, and an archive of several items. Files are sent
 * as attachments, so the browser saves them as they arrive.
 */
import { useQuery } from '@tanstack/react-query'

import { apiRequest } from './client'
import type {
  ArchiveVariant,
  DownloadEstimate,
  DownloadOption,
  DownloadRequest,
  DownloadTicket,
  IdList,
} from './types'

/** The original file of an item (sent as an attachment). */
export function originalUrl(id: string): string {
  return `/api/v1/assets/${encodeURIComponent(id)}/original`
}

function clickLink(href: string, filename?: string): void {
  const link = document.createElement('a')
  link.href = href
  // Empty: the server's file name (Content-Disposition) decides.
  link.download = filename ?? ''
  link.rel = 'noopener'
  document.body.append(link)
  link.click()
  link.remove()
}

/** `filename="…"` (or `filename*=UTF-8''…`) of a Content-Disposition header. */
export function dispositionName(header: string | null): string | null {
  if (!header) return null
  const encoded = /filename\*=UTF-8''([^;]+)/i.exec(header)
  if (encoded?.[1]) {
    try {
      return decodeURIComponent(encoded[1])
    } catch {
      // Fall back to the plain name.
    }
  }
  return /filename="?([^";]+)"?/i.exec(header)?.[1] ?? null
}

/**
 * The mock API answers in the page through a service worker, which does not
 * see the requests a download link starts; so with the mock the file is
 * fetched first and saved from memory. The real server streams it.
 */
async function saveThroughMock(url: string, filename?: string): Promise<void> {
  const response = await fetch(url, { credentials: 'same-origin' })
  if (!response.ok) return
  const name = filename ?? dispositionName(response.headers.get('content-disposition')) ?? ''
  const href = URL.createObjectURL(await response.blob())
  clickLink(href, name)
  window.setTimeout(() => URL.revokeObjectURL(href), 60_000)
}

/** Saves a file from a URL of this site (the server's file name unless one is given). */
export function saveFrom(url: string, filename?: string): void {
  if (__MOCK_API__) {
    void saveThroughMock(url, filename)
    return
  }
  clickLink(url, filename)
}

/** Saves one of an item's versions (an entry of its `downloads`, or its archive). */
export function saveDownload(option: Pick<DownloadOption, 'url'>): void {
  saveFrom(option.url)
}

/** Asks for an archive of the items (the originals with their Live Photo videos by default) and saves it. */
export async function downloadArchive(
  ids: readonly string[],
  options: { variant?: ArchiveVariant; liveVideos?: boolean } = {},
): Promise<void> {
  const ticket = await apiRequest<DownloadTicket>('POST', '/library/downloads', {
    ids,
    ...options,
  } satisfies DownloadRequest)
  saveFrom(ticket.url, ticket.filename)
}

/** The size of each kind of archive of these items, asked for while `enabled` (the menu is open). */
export function useDownloadEstimate(ids: readonly string[], enabled: boolean) {
  return useQuery({
    queryKey: ['library', 'download-estimate', [...ids].sort().join(',')],
    queryFn: ({ signal }) =>
      apiRequest<DownloadEstimate>(
        'POST',
        '/library/downloads/estimate',
        { ids } satisfies IdList,
        { signal },
      ),
    enabled: enabled && ids.length > 0,
    staleTime: 60_000,
  })
}
