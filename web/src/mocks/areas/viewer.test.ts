import { describe, expect, it } from 'vitest'

import { byteRange, webm } from '../library/video'

import { api, apiRequest } from '@/api/client'
import { ApiError } from '@/api/errors'
import type { AssetDetail, AssetPage } from '@/api/types'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

const get = <T>(path: string) => apiRequest<T>('GET', path)
const detailOf = (id: string) => get<AssetDetail>(`/assets/${encodeURIComponent(id)}`)

async function status(path: string): Promise<number> {
  try {
    await get(path)
    return 200
  } catch (error) {
    if (error instanceof ApiError) return error.status
    throw error
  }
}

async function first(query: string): Promise<string> {
  const page = await get<AssetPage>(`/library/assets?${query}&limit=1`)
  const id = page.items[0]?.id
  if (!id) throw new Error(`nothing for ${query}`)
  return id
}

describe("an item's detail", () => {
  it('describes a Live Photo: time zone, files, renditions and downloads', async () => {
    await as('super-admin')
    const id = await first('accounts=a_ming&flag=live')
    const detail = await detailOf(id)
    expect(detail.summary.id).toBe(id)
    expect(detail.tzOffset).not.toBeNull()
    expect(detail.tzName).toMatch(/\//)
    const kinds = detail.files.map((f) => f.kind)
    expect(kinds).toContain('original')
    expect(kinds).toContain('live_video')
    expect(detail.files.every((f) => f.destination === 'backup' && f.name)).toBe(true)
    expect(detail.renditions.preview?.widths.length).toBeGreaterThan(1)
    expect(detail.renditions.liveVideo?.url).toContain('/live-video?v=')
    expect(detail.renditions.video).toBeNull()
    expect(detail.downloads[0]?.variant).toBe('web')
    expect(detail.downloads.map((d) => d.variant)).toContain('live_video')
    expect(detail.archive.url).toBe(`/api/v1/assets/${encodeURIComponent(id)}/archive`)
  })

  it('gives a video a playable rendition and a poster', async () => {
    await as('super-admin')
    const detail = await detailOf(await first('kind=video'))
    expect(detail.renditions.video?.url).toContain('/video?v=')
    expect(detail.renditions.poster?.url).toContain('/poster?v=')
    expect(detail.renditions.preview).toBeNull()
    expect(detail.downloads.find((d) => d.variant === 'web')?.type).toBe('video/mp4')
  })

  it('says where an item is stored, the same as its summary', async () => {
    await as('super-admin')
    const gone = await detailOf(await first('accounts=a_ming&inIcloud=false'))
    expect(gone.summary.inIcloud).toBe(false)
    expect(gone.icloudState).toBe('gone')
    expect(gone.leftIcloudAt).not.toBeNull()
    expect(gone.files.find((f) => f.kind === 'original')?.removedFromIcloud).toBe(true)
    const here = await detailOf(await first('accounts=a_ming&inIcloud=true'))
    expect(here.icloudState).toBe('present')
  })

  it('answers 404 for an account the user does not see, and for unknown items', async () => {
    await as('super-admin')
    const ming = await first('accounts=a_ming')
    await as('user')
    // Hua sees only her own account.
    expect(await status(`/assets/${encodeURIComponent(ming)}`)).toBe(404)
    expect(await status(`/assets/${encodeURIComponent(ming)}/preview?w=640`)).toBe(404)
    expect(await status(`/assets/${encodeURIComponent(ming)}/archive`)).toBe(404)
    expect(await status('/assets/nothing~1~1')).toBe(404)
  })

  it('shows a hidden item only after the password', async () => {
    await as('super-admin')
    const user = mock.db.users.find((u) => u.id === mock.db.session.userId)
    await apiRequest('POST', '/session/elevate', { password: user?.password })
    const hidden = await first('area=hidden')
    expect((await detailOf(hidden)).summary.area).toBe('hidden')
    // A new session has not confirmed the password.
    await as('super-admin')
    expect(await status(`/assets/${encodeURIComponent(hidden)}`)).toBe(404)
    expect(await status(`/assets/${encodeURIComponent(hidden)}/original`)).toBe(404)
  })

  it('dresses two items as the designs show them, with the tweak', async () => {
    await as('super-admin', 'viewer-showcase')
    const page = await get<AssetPage>(
      '/library/assets?accounts=a_ming&flag=live&favorite=true&limit=40',
    )
    const id = (page.items.find((i) => i.width > i.height) ?? page.items[0])?.id ?? ''
    const detail = await detailOf(id)
    expect(detail.title).toBe('Sunset at Tamsui')
    expect(detail.annotations.map((a) => a.source)).toEqual(['Scene tags', 'Face detection'])
    expect(detail.files.map((f) => f.kind)).toEqual([
      'full',
      'original',
      'live_video',
      'live_video_edited',
    ])
  })
})

describe('the mock videos', () => {
  it('answers ranges the way players ask for them', () => {
    const data = Uint8Array.from({ length: 100 }, (_, i) => i)
    expect(byteRange(data, null).status).toBe(200)
    const part = byteRange(data, 'bytes=10-19')
    expect(part.status).toBe(206)
    expect([...part.body]).toEqual([10, 11, 12, 13, 14, 15, 16, 17, 18, 19])
    expect(part.headers['Content-Range']).toBe('bytes 10-19/100')
    expect(byteRange(data, 'bytes=90-').body).toHaveLength(10)
    expect(byteRange(data, 'bytes=-5').headers['Content-Range']).toBe('bytes 95-99/100')
    expect(byteRange(data, 'bytes=100-').status).toBe(416)
  })

  it('writes a WebM file with a duration and a cue per key frame', () => {
    const frames = [0, 500, 1000, 1500].map((timeMs) => ({
      timeMs,
      key: timeMs % 1000 === 0,
      data: Uint8Array.of(1, 2, 3),
    }))
    const file = webm(frames, 320, 240, 2000)
    // The EBML magic, then "webm" as the document type.
    expect([...file.slice(0, 4)]).toEqual([0x1a, 0x45, 0xdf, 0xa3])
    expect(new TextDecoder().decode(file)).toContain('webm')
    // Two clusters, one per key frame.
    const count = (bytes: number[]) => {
      let n = 0
      for (let i = 0; i + bytes.length <= file.length; i += 1) {
        if (bytes.every((b, k) => file[i + k] === b)) n += 1
      }
      return n
    }
    expect(count([0x1f, 0x43, 0xb6, 0x75])).toBe(2)
    // Four blocks of track 1, each 4 bytes of header and 3 of frame.
    expect(count([0xa3, 0x01, 0, 0, 0, 0, 0, 0, 0x07, 0x81])).toBe(4)
  })
})
