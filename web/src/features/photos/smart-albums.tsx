/**
 * Smart albums: the catalog's `SmartAlbum`s as list filters, with their
 * names, icons and how their items are counted. Words chosen by a value
 * are switch statements of literal calls, so the translation check sees
 * every sentence.
 */
import type { TFunction } from 'i18next'
import type { ComponentType } from 'react'

import type { SmartAlbumKind } from '@/api/types'
import type { IconProps } from '@/components/icons/icon'
import {
  BurstIcon,
  ClockIcon,
  FileIcon,
  HeartIcon,
  LivePhotoIcon,
  PanoramaIcon,
  PersonIcon,
  ScreenshotIcon,
  SelfieIcon,
  SlowMotionIcon,
  VideoIcon,
} from '@/components/icons/icons'
import { formatNumber } from '@/lib/format'

/** The media types the album list shows, in its order. Portraits are left out, as in the design. */
export const mediaTypeAlbums: readonly SmartAlbumKind[] = [
  'videos',
  'live_photos',
  'selfies',
  'screenshots',
  'panoramas',
  'slow_motion',
  'time_lapse',
  'bursts',
  'raw',
]

const kinds: readonly SmartAlbumKind[] = [...mediaTypeAlbums, 'favorites', 'portraits']

export function isSmartKind(text: string | undefined): text is SmartAlbumKind {
  return kinds.includes(text as SmartAlbumKind)
}

/** The list parameters of a smart album (docs/api/albums.md). */
export function smartParams(kind: SmartAlbumKind): Record<string, string> {
  switch (kind) {
    case 'favorites':
      return { favorite: 'true' }
    case 'videos':
      return { kind: 'video' }
    case 'live_photos':
      return { flag: 'live' }
    case 'selfies':
      return { flag: 'selfie' }
    case 'portraits':
      return { flag: 'portrait' }
    case 'screenshots':
      return { flag: 'screenshot' }
    case 'panoramas':
      return { flag: 'panorama' }
    case 'slow_motion':
      return { flag: 'slow_motion' }
    case 'time_lapse':
      return { flag: 'time_lapse' }
    case 'bursts':
      return { flag: 'burst' }
    case 'raw':
      return { flag: 'raw' }
  }
}

export function smartName(t: TFunction, kind: SmartAlbumKind): string {
  switch (kind) {
    case 'favorites':
      return t('Favourites')
    case 'videos':
      return t('Videos')
    case 'live_photos':
      return t('Live Photos')
    case 'selfies':
      return t('Selfies')
    case 'portraits':
      return t('Portraits')
    case 'screenshots':
      return t('Screenshots')
    case 'panoramas':
      return t('Panoramas')
    case 'slow_motion':
      return t('Slow motion')
    case 'time_lapse':
      return t('Time-lapse')
    case 'bursts':
      return t('Bursts')
    case 'raw':
      return t('RAW')
  }
}

/** How many a smart album holds, in the unit that suits it (videos, photos, bursts). */
export function smartCount(t: TFunction, kind: SmartAlbumKind, count: number): string {
  const n = formatNumber(count)
  switch (kind) {
    case 'videos':
    case 'slow_motion':
    case 'time_lapse':
      return t('{n} videos', { count, n, context: 'album', defaultValue_one: '{n} video' })
    case 'bursts':
      return t('{n} bursts', { count, n, context: 'album', defaultValue_one: '{n} burst' })
    case 'favorites':
      return t('{n} items', { count, n, defaultValue_one: '{n} item' })
    case 'live_photos':
    case 'selfies':
    case 'portraits':
    case 'screenshots':
    case 'panoramas':
    case 'raw':
      return t('{n} photos', { count, n, defaultValue_one: '{n} photo' })
  }
}

export function smartIcon(kind: SmartAlbumKind): ComponentType<IconProps> {
  switch (kind) {
    case 'favorites':
      return HeartIcon
    case 'videos':
      return VideoIcon
    case 'live_photos':
      return LivePhotoIcon
    case 'selfies':
      return SelfieIcon
    case 'portraits':
      return PersonIcon
    case 'screenshots':
      return ScreenshotIcon
    case 'panoramas':
      return PanoramaIcon
    case 'slow_motion':
      return SlowMotionIcon
    case 'time_lapse':
      return ClockIcon
    case 'bursts':
      return BurstIcon
    case 'raw':
      return FileIcon
  }
}
