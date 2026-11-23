/**
 * Mock handlers: downloads (docs/api/viewer.md). An item's original, each
 * of its files, its web version and all of them in one archive; archives of
 * several items. The mock's files are stand-ins: stills are drawings (SVG)
 * and videos short clips (WebM), named after the real file with the stand-in's
 * extension added (`IMG_4821.HEIC.svg`). The real server sends the files as
 * they came from iCloud.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockDb } from '../db'
import type { MockKit } from '../kit'
import type { GeneratedItem } from '../library/generate'
import { metadataOf } from '../library/metadata'
import { canMakeClips } from '../library/video'
import { zip } from '../library/zip'

import { findItem, thumbnailSvg } from './library'
import { clipOf, filesOf, type MockFile } from './viewer'

import type { DownloadEstimate, DownloadTicket, ArchiveVariant } from '@/api/types'

export interface StandIn {
  name: string
  type: string
  data: Uint8Array
}

function still(item: GeneratedItem, name: string): StandIn {
  const svg = thumbnailSvg(item.id, item.color, item.width, item.height, 2048)
  return { name: `${name}.svg`, type: 'image/svg+xml', data: new TextEncoder().encode(svg) }
}

async function moving(item: GeneratedItem, name: string, live: boolean): Promise<StandIn> {
  const data = canMakeClips() ? await clipOf(item, live) : new Uint8Array()
  return { name: `${name}.webm`, type: 'video/webm', data }
}

/** The mock's stand-in for an original: a large drawing, named like the item's file in iCloud. */
export function originalFile(item: GeneratedItem): StandIn {
  return still(item, metadataOf(item).fileName)
}

/** The stand-in for one of an item's files. */
export function fileStandIn(item: GeneratedItem, file: MockFile): Promise<StandIn> | StandIn {
  return file.moving
    ? moving(item, file.name, file.kind.startsWith('live'))
    : still(item, file.name)
}

function attachment(file: StandIn, cache: string): Response {
  return new HttpResponse(file.data, {
    headers: {
      'Content-Type': file.type,
      'Content-Disposition': `attachment; filename="${file.name}"`,
      'Cache-Control': cache,
    },
  })
}

const forever = 'private, max-age=31536000, immutable'

/** Unique names in an archive: `name (2).ext` for a repeat. */
function uniqueName(names: Set<string>, name: string): string {
  let out = name
  for (let n = 2; names.has(out); n += 1) out = name.replace(/(\.\w+)$/, ` (${String(n)})$1`)
  names.add(out)
  return out
}

interface Ticket {
  ids: string[]
  expires: number
  filename: string
  variant: ArchiveVariant
  liveVideos: boolean
}

const tickets = new Map<string, Ticket>()

/** The web version: the still or the video the browser shows (JPEG, MP4). */
function webFile(item: GeneratedItem): StandIn | Promise<StandIn> {
  const stem = metadataOf(item).fileName.replace(/\.\w+$/, '')
  return item.kind === 'video' ? moving(item, `${stem}.mp4`, false) : still(item, `${stem}.jpg`)
}

/** About how big an item's web version is (a long-side-2048 JPEG; a smaller MP4). */
function webSize(item: GeneratedItem): number {
  if (item.kind === 'video') return Math.round(metadataOf(item).fileSize * 0.35)
  const scale = Math.min(1, 2048 / Math.max(item.width, item.height))
  return Math.round(item.width * scale * item.height * scale * 0.18)
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit
  const visible = (id: unknown) => {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    const item = findItem(kit, db, user, String(id))
    if (!item) return { error: kit.problem(404, 'not_found') }
    return { db, item }
  }
  return [
    http.get(`${base}/assets/:id/original`, ({ params }) => {
      const found = visible(params.id)
      if ('error' in found) return found.error
      return attachment(originalFile(found.item), forever)
    }),

    // One file of the item, as saved in the backup folder.
    http.get(`${base}/assets/:id/files/:fileId`, async ({ params }) => {
      const found = visible(params.id)
      if ('error' in found) return found.error
      const file = filesOf(found.db, found.item).find((f) => f.id === String(params.fileId))
      if (file?.downloadedAt == null) return kit.problem(404, 'not_found')
      return attachment(await fileStandIn(found.item, file), forever)
    }),

    // The web version: the still or video the browser shows.
    http.get(`${base}/assets/:id/web`, async ({ params }) => {
      const found = visible(params.id)
      if ('error' in found) return found.error
      return attachment(await webFile(found.item), forever)
    }),

    // Every file of the item in one archive.
    http.get(`${base}/assets/:id/archive`, async ({ params }) => {
      const found = visible(params.id)
      if ('error' in found) return found.error
      const item = found.item
      const names = new Set<string>()
      const entries = []
      for (const file of filesOf(found.db, item)) {
        if (file.downloadedAt === null) continue
        const standIn = await fileStandIn(item, file)
        entries.push({
          name: uniqueName(names, standIn.name),
          data: standIn.data,
          date: new Date(item.localMs),
        })
      }
      const name = `${metadataOf(item).fileName.replace(/\.\w+$/, '')}.zip`
      return attachment({ name, type: 'application/zip', data: zip(entries) }, 'private, no-store')
    }),

    // The size of each kind of archive, before choosing.
    http.post(
      `${base}/library/downloads/estimate`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const body = await kit.readJson<{ ids: string[] }>(request)
        const ids = Array.isArray(body.ids) ? body.ids.map(String) : []
        if (ids.length === 0 || ids.length > 5_000) return kit.problem(422, 'validation.failed')
        const items = ids.map((id) => findItem(kit, db, user, id))
        if (items.some((item) => !item)) return kit.problem(404, 'not_found')
        const estimate: DownloadEstimate = { count: ids.length, web: 0, original: 0, liveVideos: 0 }
        for (const item of items) {
          if (!item) continue
          for (const file of filesOf(db, item)) {
            if (file.kind === 'original' || file.kind === 'original_alt') {
              estimate.original += file.size
            } else if (file.kind === 'live_video') estimate.liveVideos += file.size
          }
          estimate.web += webSize(item)
        }
        return HttpResponse.json(estimate)
      }),
    ),

    http.post(
      `${base}/library/downloads`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const body = await kit.readJson<{
          ids: string[]
          variant: ArchiveVariant
          liveVideos: boolean
        }>(request)
        const ids = Array.isArray(body.ids) ? body.ids.map(String) : []
        const variant = body.variant ?? 'original'
        if (ids.length === 0 || ids.length > 5_000 || !['original', 'web'].includes(variant)) {
          return kit.problem(422, 'validation.failed')
        }
        if (ids.some((id) => !findItem(kit, db, user, id))) return kit.problem(404, 'not_found')
        const token = Math.random().toString(36).slice(2)
        const expires = Date.now() + 10 * 60_000
        const filename = `Vault for iCloud ${new Date().toISOString().slice(0, 10)}.zip`
        tickets.set(token, {
          ids,
          expires,
          filename,
          variant,
          liveVideos: body.liveVideos !== false,
        })
        const ticket: DownloadTicket = {
          url: `${base}/downloads/${token}`,
          filename,
          expiresAt: new Date(expires).toISOString(),
        }
        return HttpResponse.json(ticket, { status: 201 })
      }),
    ),

    http.get(`${base}/downloads/:token`, async ({ params }) => {
      const db = kit.store.get()
      const user = kit.signedIn(db)
      if (!user) return kit.problem(401, 'auth.unauthenticated')
      const ticket = tickets.get(String(params.token))
      if (!ticket || ticket.expires < Date.now()) return kit.problem(404, 'not_found')
      const names = new Set<string>()
      const entries = []
      for (const id of ticket.ids) {
        const item = findItem(kit, db, user, id)
        if (!item) continue
        const date = new Date(item.localMs)
        const files: (StandIn | Promise<StandIn>)[] =
          ticket.variant === 'web' ? [webFile(item)] : []
        for (const file of filesOf(db, item)) {
          if (file.downloadedAt === null) continue
          const original = file.kind === 'original' || file.kind === 'original_alt'
          if (
            (original && ticket.variant === 'original') ||
            (file.kind === 'live_video' && ticket.liveVideos)
          ) {
            files.push(fileStandIn(item, file))
          }
        }
        for (const file of files) {
          const standIn = await file
          entries.push({ name: uniqueName(names, standIn.name), data: standIn.data, date })
        }
      }
      return attachment(
        { name: ticket.filename, type: 'application/zip', data: zip(entries) },
        'private, no-store',
      )
    }),
  ]
}

export const tweaks: Record<string, (db: MockDb) => void> = {}
