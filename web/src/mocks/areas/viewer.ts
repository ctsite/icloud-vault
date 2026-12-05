/**
 * Mock handlers: one item's detail and renditions (docs/api/viewer.md).
 * Everything follows from the mock library's item: its metadata
 * (../library/metadata.ts), its integrations' annotations, the albums it is
 * in (../library/item-albums.ts) and its files. Previews and posters are
 * drawings (SVG); videos are short clips made in the page (../library/video.ts).
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockDb } from '../db'
import { areaState, type MockKit } from '../kit'
import { dayNumber, hash, random, type GeneratedItem } from '../library/generate'
import { albumsOf } from '../library/item-albums'
import { annotationsOf, metadataOf, placeName, type ItemAnnotation } from '../library/metadata'
import { avatarUrl, facesOf } from '../library/people'
import { byteRange, canMakeClips, clipFor } from '../library/video'

import { findItem, libraryState, listFromRequest, summary, thumbnailSvg } from './library'

import type {
  AlbumRef,
  AssetDetail,
  AssetFile,
  DownloadOption,
  FileKind,
  FileState,
  PlaceName,
} from '@/api/types'

export const previewWidths = [640, 1280, 2048]
/** How long a Live Photo's moving part lasts. */
const liveMs = 2_600

// ---------------------------------------------------------------------------
// Files

/** A file of a mock item, as the catalog would keep it. */
export interface MockFile {
  id: string
  kind: FileKind
  ofMaster: boolean
  name: string
  uti: string
  /** Media type. */
  type: string
  size: number
  width: number
  height: number
  state: FileState
  checksumOk: boolean | null
  downloadedAt: number | null
  verifiedAt: number | null
  /** A video (stand-in: a clip) rather than a still (stand-in: a drawing). */
  moving: boolean
}

const types: Record<string, [string, string]> = {
  HEIC: ['public.heic', 'image/heic'],
  JPG: ['public.jpeg', 'image/jpeg'],
  PNG: ['public.png', 'image/png'],
  DNG: ['com.adobe.raw-image', 'image/x-adobe-dng'],
  MOV: ['com.apple.quicktime-movie', 'video/quicktime'],
}

export function typeOf(name: string): [string, string] {
  return types[name.split('.').pop() ?? ''] ?? ['public.data', 'application/octet-stream']
}

/** The capture time as a real instant (the item's time is local). */
function capturedAt(item: GeneratedItem): number {
  const zone = metadataOf(item).timeZone
  const sign = zone.startsWith('-') ? -1 : 1
  const [h, m] = zone.slice(1).split(':').map(Number)
  return item.localMs - sign * ((h ?? 0) * 60 + (m ?? 0)) * 60_000
}

/** Whether the item is shown edited (the showcase may say so). */
function isEdited(db: MockDb, item: GeneratedItem): boolean {
  return showcaseOf(db, item)?.edited ?? metadataOf(item).edited
}

/** The files of an item: the original, a RAW pair's other half, the edited version, a Live Photo's video. */
export function filesOf(db: MockDb, item: GeneratedItem): MockFile[] {
  const meta = metadataOf(item)
  const r = random(hash(`${item.id}:files`))
  const stem = meta.fileName.replace(/\.\w+$/, '')
  const number = stem.replace(/^IMG_/, '')
  const backedUp = Math.min(Date.now(), capturedAt(item) + (2 + Math.floor(r() * 20)) * 3_600_000)
  // Hua's account is running its first sync: the newest Live Photo videos are not in yet.
  const syncing = item.accountId === 'a_hua' && item.dayNumber >= dayNumber(new Date()) - 2
  const file = (
    kind: FileKind,
    name: string,
    size: number,
    ofMaster: boolean,
    moving: boolean,
  ): MockFile => {
    const [uti, type] = typeOf(name)
    let state: FileState = 'verified'
    if (syncing && kind === 'live_video') state = 'pending'
    else if (r() < 0.03) state = 'downloaded'
    const done = state === 'verified' || state === 'downloaded'
    return {
      id: `${item.id}~${kind}`,
      kind,
      ofMaster,
      name,
      uti,
      type,
      size,
      width: moving && kind.startsWith('live') ? Math.round(item.width / 2.8) : item.width,
      height: moving && kind.startsWith('live') ? Math.round(item.height / 2.8) : item.height,
      state,
      checksumOk: state === 'verified' ? true : null,
      downloadedAt: done ? backedUp : null,
      verifiedAt: state === 'verified' ? backedUp + 60_000 : null,
      moving,
    }
  }
  const video = item.kind === 'video'
  const out = [file('original', meta.fileName, meta.fileSize, true, video)]
  if (item.flags.includes('raw')) {
    out.push(file('original_alt', `${stem}.JPG`, Math.round(meta.fileSize * 0.12), true, false))
  }
  if (isEdited(db, item)) {
    out.unshift(
      file(
        video ? 'video_full' : 'full',
        `IMG_E${number}.${video ? 'MOV' : 'JPG'}`,
        Math.round(meta.fileSize * 0.78),
        false,
        video,
      ),
    )
  }
  if (item.flags.includes('live')) {
    out.push(file('live_video', `${stem}.MOV`, 2_400_000 + Math.floor(r() * 2_600_000), true, true))
    if (isEdited(db, item)) {
      out.push(
        file(
          'live_video_edited',
          `IMG_E${number}.MOV`,
          2_200_000 + Math.floor(r() * 2_000_000),
          false,
          true,
        ),
      )
    }
  }
  return out
}

/** Where a file lies in the backup folder (the default layout: year, month, day). */
function backupPath(item: GeneratedItem, name: string): string {
  return `${item.day.replaceAll('-', '/')}/${name}`
}

const iso = (ms: number | null) => (ms === null ? null : new Date(ms).toISOString())

function fileUrl(item: GeneratedItem, file: MockFile): string {
  return `/api/v1/assets/${encodeURIComponent(item.id)}/files/${encodeURIComponent(file.id)}`
}

// ---------------------------------------------------------------------------
// The showcase: two items dressed as the designs show them (for screenshots)

interface ViewerState {
  /** `viewer-showcase` tweak: dress two of Ming's Live Photos as the designs show them. */
  showcase: boolean
  /** The dressed items, found on first use. */
  showcaseIds: Record<string, 'desktop' | 'phone'> | null
}

function viewerState(db: MockDb): ViewerState {
  return areaState(db, 'viewer', () => ({ showcase: false, showcaseIds: null }))
}

interface Showcase {
  title: string
  description: string
  keywords: string[]
  place: PlaceName
  edited: boolean
  albums: AlbumRef[]
  annotations: ItemAnnotation[]
}

function showcaseAlbum(item: GeneratedItem, name: string, folders: string[]): AlbumRef {
  return {
    id: `al_${item.accountId}_${name.toLowerCase().replaceAll(' ', '-')}`,
    name,
    folders,
    cover: { url: `/api/v1/assets/${encodeURIComponent(item.id)}/thumb`, widths: [160, 320, 640] },
  }
}

const showcases: Record<'desktop' | 'phone', (item: GeneratedItem) => Showcase> = {
  desktop: (item) => ({
    title: 'Sunset at Tamsui',
    description: "Waiting for the sun to go down at Fisherman's Wharf with Grandma.",
    keywords: ['sunset', 'Tamsui', 'family'],
    place: placeName('TW', [
      ['Taiwan', '\u81fa\u7063'],
      ['New Taipei City', '\u65b0\u5317\u5e02'],
      ['Tamsui District', '\u6de1\u6c34\u5340'],
    ]),
    edited: true,
    albums: [
      showcaseAlbum(item, 'Sunset at Tamsui', []),
      showcaseAlbum(item, 'Northern Taiwan', ['Travel']),
    ],
    annotations: [
      {
        namespace: 'scene-tags',
        source: 'Scene tags',
        body: { labels: ['sunset', 'coast', 'pier', 'sky'] },
        minutesAfter: 23,
      },
      {
        namespace: 'face-detection',
        source: 'Face detection',
        body: {
          faces: [
            { box: { x: 0.3, y: 0.34, width: 0.08, height: 0.11 } },
            { box: { x: 0.52, y: 0.3, width: 0.09, height: 0.12 } },
          ],
        },
        minutesAfter: 31,
      },
    ],
  }),
  phone: (item) => ({
    title: 'Morning on Hehuan Mountain',
    description: 'Two degrees below zero, and an hour of waiting for the sunrise.',
    keywords: [],
    place: placeName('TW', [
      ['Taiwan', '\u81fa\u7063'],
      ['Nantou County', '\u5357\u6295\u7e23'],
      ["Ren'ai Township", '\u4ec1\u611b\u9109'],
    ]),
    edited: false,
    albums: [showcaseAlbum(item, 'Hehuan Mountain', ['Travel'])],
    annotations: [
      {
        namespace: 'scene-tags',
        source: 'Scene tags',
        body: { labels: ['sunrise', 'snow', 'mountain'] },
        minutesAfter: 18,
      },
    ],
  }),
}

let kitRef: MockKit | null = null

/** The showcase an item wears, if the tweak is on and it is one of the two. */
function showcaseOf(db: MockDb, item: GeneratedItem): Showcase | null {
  const state = viewerState(db)
  const kit = kitRef
  if (!state.showcase || !kit) return null
  if (!state.showcaseIds) {
    // A recent favourite Live Photo of Ming's account, and a recent one kept only in the vault.
    const first = (query: string) => {
      const found = listFromRequest(kit, new Request(`http://mock/api/v1/library/assets?${query}`))
      if ('error' in found) return null
      // Landscape, as the designs show it.
      const items = found.list.pageAfter(null, 40).items
      return (items.find((i) => i.width > i.height) ?? items[0])?.id ?? null
    }
    const desktop = first('accounts=a_ming&flag=live&favorite=true')
    const phone = first('accounts=a_ming&flag=live&inIcloud=false')
    state.showcaseIds = {}
    if (desktop) state.showcaseIds[desktop] = 'desktop'
    if (phone) state.showcaseIds[phone] = 'phone'
  }
  const which = state.showcaseIds[item.id]
  return which ? showcases[which](item) : null
}

// ---------------------------------------------------------------------------
// The detail

function renditionVersion(db: MockDb, item: GeneratedItem): string {
  return hash(`${item.id}:${isEdited(db, item) ? 'edited' : 'original'}`).toString(36)
}

/** What can be downloaded: the web version, then each file on the NAS. */
export function downloadsOf(db: MockDb, item: GeneratedItem): DownloadOption[] {
  const meta = metadataOf(item)
  const stem = meta.fileName.replace(/\.\w+$/, '')
  const id = encodeURIComponent(item.id)
  const video = item.kind === 'video'
  const out: DownloadOption[] = [
    {
      variant: 'web',
      name: `${stem}.${video ? 'mp4' : 'jpg'}`,
      type: video ? 'video/mp4' : 'image/jpeg',
      size: null,
      url: `/api/v1/assets/${id}/web`,
    },
  ]
  const variant: Partial<Record<FileKind, DownloadOption['variant']>> = {
    original: 'original',
    original_alt: 'alternate',
    full: 'edited',
    video_full: 'edited',
    live_video: 'live_video',
    live_video_edited: 'edited_live_video',
  }
  const order: DownloadOption['variant'][] = [
    'web',
    'original',
    'alternate',
    'edited',
    'live_video',
    'edited_live_video',
  ]
  for (const file of filesOf(db, item)) {
    const v = variant[file.kind]
    if (!v || file.downloadedAt === null) continue
    out.push({
      variant: v,
      name: file.name,
      type: file.type,
      size: file.size,
      url: fileUrl(item, file),
    })
  }
  return out.sort((a, b) => order.indexOf(a.variant) - order.indexOf(b.variant))
}

export function detailOf(db: MockDb, item: GeneratedItem): AssetDetail {
  const state = libraryState(db)
  const meta = metadataOf(item)
  const dressed = showcaseOf(db, item)
  const edited = isEdited(db, item)
  const id = encodeURIComponent(item.id)
  const v = renditionVersion(db, item)
  const sign = meta.timeZone.startsWith('-') ? -1 : 1
  const [h, m] = meta.timeZone.slice(1).split(':').map(Number)
  const captured = capturedAt(item)
  const files: AssetFile[] = filesOf(db, item).map((file) => ({
    id: file.id,
    kind: file.kind,
    ofMaster: file.ofMaster,
    destination: 'backup',
    uti: file.uti,
    width: file.width,
    height: file.height,
    size: file.size,
    state: file.state,
    checksumOk: file.checksumOk,
    downloadedAt: iso(file.downloadedAt),
    verifiedAt: iso(file.verifiedAt),
    removedFromIcloud: !item.inIcloud && file.ofMaster,
    name: file.name,
    path: file.downloadedAt === null ? null : backupPath(item, file.name),
    url: file.downloadedAt === null ? null : fileUrl(item, file),
  }))
  const video = item.kind === 'video'
  const live = item.flags.includes('live')
  const annotations = dressed?.annotations ?? annotationsOf(item)
  const exposure = meta.exposure
  return {
    summary: summary(state, item),
    addedAt: iso(captured + 60_000),
    tzOffset: sign * ((h ?? 0) * 3600 + (m ?? 0) * 60),
    tzName: meta.timeZoneName,
    title: dressed?.title ?? meta.title,
    description: dressed?.description ?? meta.description,
    keywords: dressed?.keywords ?? meta.keywords,
    location: meta.place
      ? { latitude: meta.place.latitude, longitude: meta.place.longitude, altitude: null }
      : null,
    place: (dressed?.place ?? meta.place?.label)?.full.en ?? null,
    placeName: dressed?.place ?? meta.place?.label ?? null,
    edited,
    icloudState: item.inIcloud ? 'present' : 'gone',
    leftIcloudAt: iso(item.leftIcloudAt),
    trashedAt: iso(state.trashed[item.id]?.at ?? null),
    master: {
      filename: meta.fileName,
      itemType: typeOf(meta.fileName)[0],
      width: item.width,
      height: item.height,
    },
    files,
    derivatives: [
      {
        id: `${item.id}~thumb`,
        purpose: 'thumb',
        source: 'apple',
        format: 'image/jpeg',
        width: 480,
        height: Math.round((480 * item.height) / item.width),
        size: 42_000,
        contentHash: v,
        ready: true,
      },
      video
        ? {
            id: `${item.id}~poster`,
            purpose: 'poster',
            source: 'local',
            format: 'image/jpeg',
            width: item.width,
            height: item.height,
            size: 380_000,
            contentHash: v,
            ready: true,
          }
        : {
            id: `${item.id}~preview`,
            purpose: 'preview',
            source: 'apple',
            format: 'image/jpeg',
            width: 2048,
            height: Math.round((2048 * item.height) / item.width),
            size: 640_000,
            contentHash: v,
            ready: true,
          },
      ...(video || live
        ? [
            {
              id: `${item.id}~video`,
              purpose: 'video' as const,
              source: 'local' as const,
              format: 'video/mp4',
              width: Math.min(item.width, 1080),
              height: Math.min(item.height, 1920),
              size: null,
              contentHash: v,
              ready: true,
            },
          ]
        : []),
    ],
    exif:
      meta.camera === null
        ? null
        : {
            cameraMake: meta.camera.make,
            cameraModel: meta.camera.model,
            lens: meta.camera.lens,
            focalLength: exposure?.focalLength ?? null,
            focalLength35mm: exposure?.focalLength35mm ?? null,
            fNumber: exposure?.fNumber ?? null,
            exposureTime: exposure ? exposureSeconds(exposure.exposureTime) : null,
            iso: exposure?.iso ?? null,
            width: item.width,
            height: item.height,
            durationMs: item.durationMs,
            videoCodec: video ? 'hvc1' : null,
            frameRate: video ? 30 : null,
          },
    albums: dressed?.albums ?? albumsOf(db, item),
    annotations: annotations.map((a, i) => ({
      id: `${item.id}~annotation~${String(i)}`,
      namespace: a.namespace,
      body: a.body,
      createdAt: new Date(Math.min(Date.now(), captured + a.minutesAfter * 60_000)).toISOString(),
      updatedAt: new Date(Math.min(Date.now(), captured + a.minutesAfter * 60_000)).toISOString(),
      source: a.source,
    })),
    people: facesOf(item, edited).flatMap(({ person, box }) =>
      person.name ? [{ id: person.id, name: person.name, box, avatar: avatarUrl(person) }] : [],
    ),
    renditions: {
      preview: video ? null : { url: `/api/v1/assets/${id}/preview?v=${v}`, widths: previewWidths },
      video: video ? { url: `/api/v1/assets/${id}/video?v=${v}`, type: 'video/webm' } : null,
      liveVideo: live
        ? { url: `/api/v1/assets/${id}/live-video?v=${v}`, type: 'video/webm' }
        : null,
      poster: video ? { url: `/api/v1/assets/${id}/poster?v=${v}` } : null,
    },
    downloads: downloadsOf(db, item),
    archive: {
      url: `/api/v1/assets/${id}/archive`,
      name: `${meta.fileName.replace(/\.\w+$/, '')}.zip`,
    },
  }
}

function exposureSeconds(text: string): number {
  const [a, b] = text.split('/').map(Number)
  return b ? (a ?? 1) / b : (a ?? 0)
}

/** The clip standing in for an item's video or Live Photo. */
export function clipOf(item: GeneratedItem, live: boolean): Promise<Uint8Array> {
  return clipFor(`${item.id}:${live ? 'live' : 'video'}`, {
    width: item.width,
    height: item.height,
    durationMs: live ? liveMs : (item.durationMs ?? 3_000),
    color: item.color,
    seed: hash(item.id),
  })
}

const forever = 'private, max-age=31536000, immutable'

/** A video answer: the clip, or the part a `Range` asks for. */
export async function videoResponse(
  kit: MockKit,
  item: GeneratedItem,
  live: boolean,
  request: Request,
): Promise<Response> {
  if (!canMakeClips()) return kit.problem(404, 'not_found')
  const part = byteRange(await clipOf(item, live), request.headers.get('range'))
  return new HttpResponse(part.body, {
    status: part.status,
    headers: { 'Content-Type': 'video/webm', 'Cache-Control': forever, ...part.headers },
  })
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit
  kitRef = kit
  const item = (id: unknown) => {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    const found = findItem(kit, db, user, String(id))
    if (!found) return { error: kit.problem(404, 'not_found') }
    return { db, item: found }
  }
  return [
    http.get(
      `${base}/assets/:id`,
      route(({ params, request }) => {
        const found = item(params.id)
        if ('error' in found) return found.error
        const detail = detailOf(found.db, found.item)
        const tag = `"${hash(JSON.stringify(detail)).toString(36)}"`
        const headers = { ETag: tag, 'Cache-Control': 'private, no-cache' }
        if (request.headers.get('if-none-match') === tag) {
          return new HttpResponse(null, { status: 304, headers })
        }
        return HttpResponse.json(detail, { headers })
      }),
    ),

    http.get(`${base}/assets/:id/preview`, ({ params, request }) => {
      const found = item(params.id)
      if ('error' in found) return found.error
      const asked = Number(new URL(request.url).searchParams.get('w') ?? 1280)
      const w = previewWidths.find((width) => width >= asked) ?? previewWidths.at(-1) ?? 1280
      const it = found.item
      return new HttpResponse(thumbnailSvg(it.id, it.color, it.width, it.height, w), {
        headers: { 'Content-Type': 'image/svg+xml', 'Cache-Control': forever },
      })
    }),

    http.get(`${base}/assets/:id/poster`, ({ params }) => {
      const found = item(params.id)
      if ('error' in found) return found.error
      const it = found.item
      return new HttpResponse(thumbnailSvg(it.id, it.color, it.width, it.height, 1280), {
        headers: { 'Content-Type': 'image/svg+xml', 'Cache-Control': forever },
      })
    }),

    http.get(`${base}/assets/:id/video`, async ({ params, request }) => {
      const found = item(params.id)
      if ('error' in found) return found.error
      if (found.item.kind !== 'video') return kit.problem(404, 'not_found')
      return videoResponse(kit, found.item, false, request)
    }),

    http.get(`${base}/assets/:id/live-video`, async ({ params, request }) => {
      const found = item(params.id)
      if ('error' in found) return found.error
      if (!found.item.flags.includes('live')) return kit.problem(404, 'not_found')
      return videoResponse(kit, found.item, true, request)
    }),
  ]
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=…&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** Two of Ming's Live Photos dressed as the viewer's designs show them (title, places, albums, annotations). */
  'viewer-showcase': (db) => {
    viewerState(db).showcase = true
  },
}
