/**
 * The albums an item is in, for the viewer's info (`albums` of
 * `GET /assets/{id}`): the albums area's mock answers from its albums'
 * members, so the viewer's links open the album pages.
 */
import { albumRefsOf } from '../areas/albums'
import type { MockDb } from '../db'

import type { GeneratedItem } from './generate'

import type { AlbumRef } from '@/api/types'

export function albumsOf(db: MockDb, item: GeneratedItem): AlbumRef[] {
  return albumRefsOf(db, item)
}
