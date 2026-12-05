/**
 * The viewer's words chosen by a value: file versions, their download state,
 * download menu entries. Literal calls, so the translation check sees each.
 */
import type { TFunction } from 'i18next'

import type { AssetFile, DownloadOption } from '@/api/types'
import type { Tone } from '@/components/ui/status'

import { fileType } from './format'

/** A backup file's version, as the file list names it. */
export function fileKindLabel(t: TFunction, file: Pick<AssetFile, 'kind'>): string {
  switch (file.kind) {
    case 'original':
      return t('Original')
    case 'original_alt':
      return t('Paired file')
    case 'full':
    case 'video_full':
      return t('Edited version')
    case 'live_video':
      return t('Live Photo video')
    case 'live_video_edited':
      return t('Edited Live Photo video')
    case 'large':
    case 'medium':
    case 'thumb':
    case 'video_medium':
    case 'video_small':
      return t('Smaller copy')
    case 'sidecar':
      return t('Edit data')
  }
}

/** Where a file's download stands, as a status label (dot and words). */
export function fileStateLabel(
  t: TFunction,
  file: Pick<AssetFile, 'state' | 'checksumOk'>,
): { tone: Tone; text: string } {
  if (file.checksumOk === false) return { tone: 'err', text: t('Checksum mismatch') }
  switch (file.state) {
    case 'verified':
      return { tone: 'ok', text: t('Verified') }
    case 'downloaded':
      return { tone: 'sync', text: t('Not verified yet') }
    case 'pending':
    case 'downloading':
      return { tone: 'sync', text: t('Waiting to download') }
    case 'failed':
      return { tone: 'err', text: t('Download failed') }
    case 'skipped':
      return { tone: 'off', text: t('Not backed up') }
    case 'removed':
      return { tone: 'off', text: t('Left iCloud before it was downloaded') }
  }
}

/** A download menu entry: what it is and its file type. */
export function downloadLabel(
  t: TFunction,
  option: Pick<DownloadOption, 'variant' | 'name'>,
  /** The item's file is a shared album's reduced copy, not an original. */
  reduced = false,
): string {
  const type = fileType(option.name)
  switch (option.variant) {
    case 'web':
      return t('Web version ({type})', { type })
    case 'original':
      return reduced ? t('Reduced copy ({type})', { type }) : t('Original ({type})', { type })
    case 'alternate':
      return t('Paired file ({type})', { type })
    case 'edited':
      return t('Edited version ({type})', { type })
    case 'live_video':
      return t('Live Photo video ({type})', { type })
    case 'edited_live_video':
      return t('Edited Live Photo video ({type})', { type })
  }
}
