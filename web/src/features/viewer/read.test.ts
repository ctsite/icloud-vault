import { describe, expect, it } from 'vitest'

import { boxesOf, peopleBoxes, readAnnotation, readBox } from './annotations'
import {
  cameraName,
  dimensionsText,
  exposureTimeText,
  fileType,
  formatOffset,
  formatTaken,
  lensName,
  opticsText,
  zoneName,
  backupLocation,
} from './format'
import { listHref } from './list-href'

import type { Annotation, Exif } from '@/api/types'
import { listSource } from '@/features/library/list-source'

const annotation = (body: unknown): Annotation => ({
  id: 'n1',
  namespace: 'scene-tags',
  body,
  createdAt: '2026-11-22T10:05:00Z',
  updatedAt: '2026-11-22T10:05:00Z',
  source: 'Scene tags',
})

describe("the people's faces, from iCloud", () => {
  it('are drawn with the names, only where iCloud gives a box on this version', () => {
    const box = { x: 0.1, y: 0.2, width: 0.1, height: 0.13 }
    expect(
      peopleBoxes([
        { id: 'p1', name: 'Alex Example', box, avatar: null },
        { id: 'p2', name: 'Sam Example', box: null, avatar: null },
      ]),
    ).toEqual([{ box, label: 'Alex Example' }])
    expect(peopleBoxes(undefined)).toEqual([])
  })
})

describe('annotations', () => {
  it('reads labels, a description and boxes, and keeps the rest as data', () => {
    const shown = readAnnotation(
      annotation({
        labels: ['sunset', '', 'coast'],
        description: 'Two people on a pier',
        faces: [{ box: { x: 0.1, y: 0.2, width: 0.1, height: 0.15 }, name: 'Grandma' }],
        objects: [
          { label: 'dog', box: { x: 0.5, y: 0.5, width: 0.2, height: 0.2 }, confidence: 0.9 },
        ],
        model: 'v3',
      }),
    )
    expect(shown.labels).toEqual(['sunset', 'coast'])
    expect(shown.description).toBe('Two people on a pier')
    expect(shown.faces).toEqual([
      { box: { x: 0.1, y: 0.2, width: 0.1, height: 0.15 }, label: 'Grandma' },
    ])
    expect(shown.objects[0]?.label).toBe('dog')
    expect(boxesOf(shown)).toHaveLength(2)
    expect(shown.other).toEqual({ model: 'v3' })
    expect(shown.source).toBe('Scene tags')
  })

  it('shows anything it does not know as data', () => {
    expect(readAnnotation(annotation([1, 2, 3])).other).toEqual([1, 2, 3])
    expect(readAnnotation(annotation('text')).other).toBe('text')
    // Labels that are not all text, and boxes out of range, are data too.
    const odd = readAnnotation(
      annotation({ labels: ['a', 2], faces: [{ box: { x: 2, y: 0, width: 0.1, height: 0.1 } }] }),
    )
    expect(odd.labels).toEqual([])
    expect(odd.faces).toEqual([])
    expect(odd.other).toEqual({
      labels: ['a', 2],
      faces: [{ box: { x: 2, y: 0, width: 0.1, height: 0.1 } }],
    })
    expect(readAnnotation(annotation({ labels: ['a'] })).other).toBeNull()
  })

  it('names the source by the namespace when the server sends no name', () => {
    expect(readAnnotation({ ...annotation({}), source: '' }).source).toBe('scene-tags')
  })

  it('keeps boxes inside the photo', () => {
    const clipped = readBox({ x: 0.9, y: 0.8, width: 0.5, height: 0.5 })
    expect(clipped?.width).toBeCloseTo(0.1)
    expect(clipped?.height).toBeCloseTo(0.2)
    expect(readBox({ x: 0, y: 0, width: 0, height: 0.5 })).toBeNull()
    expect(readBox(null)).toBeNull()
  })
})

describe('how the viewer words an item', () => {
  const now = new Date(2026, 10, 24)

  it('says when it was taken, with the weekday and the year as asked', () => {
    const at = '2026-11-22T17:42:05'
    // Chinese: date, weekday and time apart; the year only when asked or not this year.
    const zh = (text: string) => text.split(' ')
    const [day, weekday, time] = zh(formatTaken(at, 'zh-TW', { weekday: true, year: 'auto', now }))
    expect(day).toMatch(/^11\D+22\D+$/)
    expect(weekday).toMatch(/^\D+$/)
    expect(time).toBe('17:42')
    expect(zh(formatTaken(at, 'zh-TW', { weekday: true, year: 'always', now }))[0]).toMatch(
      /^2026\D+11\D+22\D+$/,
    )
    expect(
      zh(formatTaken('2023-02-05T06:48:00', 'zh-TW', { weekday: false, year: 'auto', now })),
    ).toEqual([expect.stringMatching(/^2023\D+2\D+5\D+$/), '06:48'])
    expect(formatTaken(at, 'en', { weekday: true, year: 'auto', now })).toBe('Sun, Nov 22, 17:42')
  })

  it('never moves the local time to the reader’s zone', () => {
    // Late at night where it was taken stays late at night.
    expect(formatTaken('2026-11-22T23:59:00', 'en', { weekday: false, year: 'always', now })).toBe(
      'Nov 22, 2026, 23:59',
    )
  })

  it('writes the offset and names the zone', () => {
    expect(formatOffset(8 * 3600)).toBe('GMT+8')
    expect(formatOffset(5.5 * 3600)).toBe('GMT+5:30')
    expect(formatOffset(-3 * 3600)).toBe('GMT-3')
    expect(formatOffset(0)).toBe('GMT')
    expect(zoneName('Asia/Taipei', '2026-11-22T17:42:00', 8 * 3600, 'en')).toBe(
      'Taiwan Standard Time',
    )
    expect(zoneName(null, '2026-11-22T17:42:00', 0, 'en')).toBeNull()
    expect(zoneName('Not/AZone', '2026-11-22T17:42:00', 0, 'en')).toBeNull()
  })

  it('names the camera and its settings', () => {
    const exif: Exif = {
      cameraMake: 'Apple',
      cameraModel: 'iPhone 15 Pro',
      lens: 'iPhone 15 Pro back camera 6.86mm f/1.78',
      focalLength: 6.86,
      focalLength35mm: 24,
      fNumber: 1.78,
      exposureTime: 1 / 1250,
      iso: 64,
      width: 4032,
      height: 3024,
      durationMs: null,
      videoCodec: null,
      frameRate: null,
    }
    expect(cameraName(exif)).toBe('iPhone 15 Pro')
    expect(lensName(exif)).toBeNull()
    expect(opticsText(exif)).toBe('24 mm f/1.78')
    expect(exposureTimeText(exif.exposureTime ?? 0)).toBe('1/1250')
    expect(exposureTimeText(2)).toBe('2')
    expect(exposureTimeText(0.5)).toBe('0.5')
    const canon = {
      ...exif,
      cameraMake: 'Canon',
      cameraModel: 'EOS R6',
      lens: 'RF24-105mm F4 L IS USM',
    }
    expect(cameraName(canon)).toBe('Canon EOS R6')
    expect(lensName(canon)).toBe('RF24-105mm F4 L IS USM')
    expect(cameraName({ ...exif, cameraModel: null })).toBe('Apple')
    expect(
      opticsText({ ...exif, focalLength35mm: null, focalLength: null, fNumber: null }),
    ).toBeNull()
    expect(dimensionsText(4032, 3024)).toBe('4032 × 3024')
  })

  it('names file types the way people know them', () => {
    expect(fileType('IMG_4821.HEIC')).toBe('HEIC')
    expect(fileType('IMG_4821.jpg')).toBe('JPEG')
    expect(fileType('IMG_4821.mov')).toBe('MOV')
  })
})

describe('closing a viewer opened from a link', () => {
  it('goes to the page of its list', () => {
    expect(listHref(listSource())).toBe('/')
    expect(listHref(listSource({ accounts: ['a_ming'] }))).toBe('/')
    expect(listHref(listSource({ accounts: ['a_ming'], kind: 'video' }))).toBe(
      '/albums/smart/videos?account=a_ming',
    )
    expect(listHref(listSource({ area: 'trash' }))).toBe('/trash')
    expect(listHref(listSource({ area: 'hidden' }))).toBe('/hidden')
    expect(listHref(listSource({ order: 'left', inIcloud: false }))).toBe('/left-icloud')
    expect(listHref(listSource({ album: 'al 1' }))).toBe('/albums/al%201')
  })
})

describe('where the original lies', () => {
  it('is said from the account folder', () => {
    expect(backupLocation('2025/08/10/IMG_3301.JPG', { folderMove: null })).toEqual({
      inAccountFolder: true,
      path: 'photos/2025/08/10/IMG_3301.JPG',
    })
  })

  it('is said from the photos folder while the account waits to leave the older layout', () => {
    const account = { folderMove: { cause: 'upgrade', state: 'waiting', reason: null } } as const
    expect(backupLocation('2025/IMG.JPG', account)).toEqual({
      inAccountFolder: false,
      path: '2025/IMG.JPG',
    })
  })
})
