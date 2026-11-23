/**
 * Mock handlers: downloading originals and archives (docs/api/viewer.md).
 * The mock's "originals" are drawings (SVG) named after the item; the real
 * server sends the files as they came from iCloud.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockDb } from '../db'
import type { MockKit } from '../kit'
import type { GeneratedItem } from '../library/generate'
import { metadataOf } from '../library/metadata'
import { zip } from '../library/zip'

import { findItem, thumbnailSvg } from './library'

import type { DownloadTicket } from '@/api/types'

/** The mock's stand-in for an original: a large drawing, named like the item's file in iCloud. */
export function originalFile(item: GeneratedItem): {
  name: string
  type: string
  data: Uint8Array
} {
  const stem = metadataOf(item).fileName.replace(/\.\w+$/, '')
  const svg = thumbnailSvg(item.id, item.color, item.width, item.height, 2048)
  return { name: `${stem}.svg`, type: 'image/svg+xml', data: new TextEncoder().encode(svg) }
}

const tickets = new Map<string, { ids: string[]; expires: number; filename: string }>()

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit
  return [
    http.get(`${base}/assets/:id/original`, ({ params }) => {
      const db = kit.store.get()
      const user = kit.signedIn(db)
      if (!user) return kit.problem(401, 'auth.unauthenticated')
      const item = findItem(kit, db, user, String(params.id))
      if (!item) return kit.problem(404, 'not_found')
      const file = originalFile(item)
      return new HttpResponse(file.data, {
        headers: {
          'Content-Type': file.type,
          'Content-Disposition': `attachment; filename="${file.name}"`,
          'Cache-Control': 'private, max-age=31536000, immutable',
        },
      })
    }),

    http.post(
      `${base}/library/downloads`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const body = await kit.readJson<{ ids: string[] }>(request)
        const ids = Array.isArray(body.ids) ? body.ids.map(String) : []
        if (ids.length === 0 || ids.length > 5_000) return kit.problem(422, 'validation.failed')
        if (ids.some((id) => !findItem(kit, db, user, id))) return kit.problem(404, 'not_found')
        const token = Math.random().toString(36).slice(2)
        const expires = Date.now() + 10 * 60_000
        const filename = `Vault for iCloud ${new Date().toISOString().slice(0, 10)}.zip`
        tickets.set(token, { ids, expires, filename })
        const ticket: DownloadTicket = {
          url: `${base}/downloads/${token}`,
          filename,
          expiresAt: new Date(expires).toISOString(),
        }
        return HttpResponse.json(ticket, { status: 201 })
      }),
    ),

    http.get(`${base}/downloads/:token`, ({ params }) => {
      const db = kit.store.get()
      const user = kit.signedIn(db)
      if (!user) return kit.problem(401, 'auth.unauthenticated')
      const ticket = tickets.get(String(params.token))
      if (!ticket || ticket.expires < Date.now()) return kit.problem(404, 'not_found')
      const names = new Set<string>()
      const entries = ticket.ids.flatMap((id) => {
        const item = findItem(kit, db, user, id)
        if (!item) return []
        const file = originalFile(item)
        let name = file.name
        for (let n = 2; names.has(name); n += 1) name = file.name.replace(/(\.\w+)$/, ` (${n})$1`)
        names.add(name)
        return [{ name, data: file.data, date: new Date(item.localMs) }]
      })
      return new HttpResponse(zip(entries), {
        headers: {
          'Content-Type': 'application/zip',
          'Content-Disposition': `attachment; filename="${ticket.filename}"`,
        },
      })
    }),
  ]
}

export const tweaks: Record<string, (db: MockDb) => void> = {}
