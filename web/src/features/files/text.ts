/**
 * How the files pages say things: an item's kind and size, where it is,
 * a drive's name.
 */
import { useTranslation } from 'react-i18next'

import { isWaiting, kindLabel } from './kinds'

import type { FileItem } from '@/api/types'
import { paths } from '@/app/paths'
import { formatBytes, formatNumber } from '@/lib/format'

type T = ReturnType<typeof useTranslation>['t']

/** "Ming's iCloud Drive". */
export function driveName(t: T, name: string): string {
  return t('{name} Drive', { name })
}

/** "PDF document, 1.2 MB" or "Folder, 12 items". */
export function useItemLine() {
  const { t } = useTranslation()
  return (item: Pick<FileItem, 'kind' | 'extension' | 'appFolder' | 'size' | 'itemCount'>) => {
    const kind = kindLabel(t, item)
    const amount =
      item.kind === 'folder'
        ? t('{n} items', {
            count: item.itemCount ?? 0,
            n: formatNumber(item.itemCount ?? 0),
            defaultValue_one: '{n} item',
          })
        : formatBytes(item.size ?? 0)
    return t('{kind}, {amount}', { kind, amount })
  }
}

/** Where an item is: its folders from the drive's top level, joined with ›. */
export function pathText(path: readonly { name: string }[]): string {
  return path.map((crumb) => crumb.name).join(' › ')
}

/** Whether the preview shows more than the icon. */
export function canPreview(item: Pick<FileItem, 'kind' | 'preview' | 'state'>): boolean {
  return item.kind === 'file' && item.preview !== 'none' && !isWaiting(item)
}

/** Where an item opens: its folder, or its preview (stepping through `folderId`'s files). */
export function itemHref(item: Pick<FileItem, 'id' | 'kind'>, folderId: string): string {
  return item.kind === 'folder' ? paths.folder(item.id) : paths.file(item.id, folderId)
}
