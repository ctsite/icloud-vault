/**
 * Downloads (docs/api/viewer.md): an item's original, and an archive of
 * several. The archive is made by the server and fetched by its URL, so the
 * browser saves it as it arrives.
 */
import { apiRequest } from './client'
import type { DownloadTicket } from './types'

/** The original file of an item (sent as an attachment). */
export function originalUrl(id: string): string {
  return `/api/v1/assets/${encodeURIComponent(id)}/original`
}

/** Saves a file from a URL of this site. */
export function saveFrom(url: string, filename?: string): void {
  const link = document.createElement('a')
  link.href = url
  if (filename) link.download = filename
  link.rel = 'noopener'
  document.body.append(link)
  link.click()
  link.remove()
}

/** Asks for an archive of the items and saves it. */
export async function downloadArchive(ids: readonly string[]): Promise<void> {
  const ticket = await apiRequest<DownloadTicket>('POST', '/library/downloads', { ids })
  saveFrom(ticket.url, ticket.filename)
}
