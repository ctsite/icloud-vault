/**
 * The albums an item is in, for the viewer's info (`albums` of
 * `GET /assets/{id}`). A stand-in until the albums area's mock keeps real
 * albums: then this function answers from their members, with the same
 * shape. Deterministic: an item taken away from home is in that trip's
 * album, inside the "Travel" folder; a few others are in "Family".
 */
import type { MockDb } from '../db'

import { hash, random, type GeneratedItem } from './generate'
import { metadataOf } from './metadata'

import type { AlbumRef } from '@/api/types'

const trips: Record<string, string> = {
  'Shibuya, Tokyo': 'Tokyo',
  'Higashiyama, Kyoto': 'Kyoto',
  'West Central District, Tainan': 'Tainan',
  'Hualien City, Hualien': 'Hualien',
  'Jung-gu, Seoul': 'Seoul',
  '4th Arrondissement, Paris': 'Paris',
}

function thumbOf(id: string): AlbumRef['cover'] {
  return { url: `/api/v1/assets/${encodeURIComponent(id)}/thumb`, widths: [160, 320, 640] }
}

export function albumsOf(_db: MockDb, item: GeneratedItem): AlbumRef[] {
  const out: AlbumRef[] = []
  const place = metadataOf(item).place?.name
  const trip = place ? trips[place] : undefined
  if (trip) {
    out.push({
      id: `al_${item.accountId}_${trip.toLowerCase()}`,
      name: trip,
      folders: ['Travel'],
      cover: thumbOf(item.id),
    })
  }
  if (random(hash(`${item.id}:albums`))() < 0.06) {
    out.push({
      id: `al_${item.accountId}_family`,
      name: 'Family',
      folders: [],
      cover: thumbOf(item.id),
    })
  }
  return out
}
