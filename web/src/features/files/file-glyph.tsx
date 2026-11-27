/**
 * An item's icon in its rounded tile, as the lists draw it: folders on the
 * brand's soft colour, files on the muted one. A file not downloaded yet
 * dims its icon only (its name and details read as usual).
 */
import type { ComponentType } from 'react'

import { glyphOf, isWaiting, type FileGlyphKind } from './kinds'

import type { FileItem } from '@/api/types'
import {
  ArchiveIcon,
  AudioIcon,
  DesktopIcon,
  FileIcon,
  FileTextIcon,
  FolderIcon,
  PhotoIcon,
  SheetIcon,
  SlidesIcon,
  VideoIcon,
} from '@/components/icons/icons'
import type { IconProps } from '@/components/icons/icon'
import { cn } from '@/lib/utils'

const icons: Record<FileGlyphKind, ComponentType<IconProps>> = {
  folder: FolderIcon,
  desktop: DesktopIcon,
  pdf: FileTextIcon,
  text: FileTextIcon,
  image: PhotoIcon,
  video: VideoIcon,
  audio: AudioIcon,
  sheet: SheetIcon,
  slides: SlidesIcon,
  archive: ArchiveIcon,
  file: FileIcon,
}

export function FileGlyph({
  item,
  top = false,
  size = 'default',
  className,
}: {
  item: Pick<FileItem, 'kind' | 'extension' | 'name' | 'state'>
  /** In the drive's top level (its Desktop folder gets a computer). */
  top?: boolean
  size?: 'default' | 'large' | 'huge'
  className?: string
}) {
  const kind = glyphOf(item, top)
  const Icon = icons[kind]
  const folder = item.kind === 'folder'
  return (
    <span
      aria-hidden="true"
      className={cn(
        'grid flex-none place-items-center',
        size === 'default' && 'size-8 rounded-[9px]',
        size === 'large' && 'size-11 rounded-xl',
        size === 'huge' && 'size-14 rounded-2xl',
        folder ? 'bg-primary-soft text-primary-soft-foreground' : 'bg-muted text-muted-foreground',
        className,
      )}
    >
      <Icon
        size={size === 'huge' ? 28 : size === 'large' ? 24 : 18}
        className={cn(isWaiting(item) && 'opacity-45')}
      />
    </span>
  )
}
