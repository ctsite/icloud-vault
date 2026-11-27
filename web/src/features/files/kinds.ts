/**
 * What a file is, as the lists say it ("PDF document", "Numbers
 * spreadsheet"), and which icon it gets. By the extension, as iCloud Drive
 * names files; folders are folders, an app's own folder says so.
 */
import type { TFunction } from 'i18next'

import type { FileItem } from '@/api/types'

export type FileGlyphKind =
  | 'folder'
  | 'desktop'
  | 'pdf'
  | 'text'
  | 'image'
  | 'video'
  | 'audio'
  | 'sheet'
  | 'slides'
  | 'archive'
  | 'file'

const glyphs: Record<string, FileGlyphKind> = {
  pdf: 'pdf',
  txt: 'text',
  md: 'text',
  rtf: 'text',
  log: 'text',
  csv: 'sheet',
  json: 'text',
  pages: 'text',
  doc: 'text',
  docx: 'text',
  jpg: 'image',
  jpeg: 'image',
  png: 'image',
  gif: 'image',
  webp: 'image',
  heic: 'image',
  heif: 'image',
  tif: 'image',
  tiff: 'image',
  mov: 'video',
  mp4: 'video',
  m4v: 'video',
  m4a: 'audio',
  mp3: 'audio',
  wav: 'audio',
  aac: 'audio',
  numbers: 'sheet',
  xls: 'sheet',
  xlsx: 'sheet',
  key: 'slides',
  ppt: 'slides',
  pptx: 'slides',
  zip: 'archive',
  gz: 'archive',
  rar: 'archive',
  '7z': 'archive',
}

/** Not on the NAS yet: the first sync or a new file. */
export function isWaiting(item: Pick<FileItem, 'state'>): boolean {
  return item.state === 'pending' || item.state === 'downloading'
}

/** The icon of an item. The drive's Desktop folder gets a computer. */
export function glyphOf(
  item: Pick<FileItem, 'kind' | 'extension' | 'name'>,
  top = false,
): FileGlyphKind {
  if (item.kind === 'folder') return top && item.name === 'Desktop' ? 'desktop' : 'folder'
  return glyphs[item.extension ?? ''] ?? 'file'
}

/** "PDF document", "Numbers spreadsheet", "Folder": the list's Kind column. */
export function kindLabel(
  t: TFunction,
  item: Pick<FileItem, 'kind' | 'extension' | 'appFolder'>,
): string {
  if (item.kind === 'folder') return item.appFolder ? t("An app's folder") : t('Folder')
  const ext = item.extension ?? ''
  switch (ext) {
    case 'pdf':
      return t('PDF document')
    case 'txt':
    case 'log':
      return t('Plain text')
    case 'md':
      return t('Markdown text')
    case 'csv':
      return t('CSV table')
    case 'pages':
      return t('Pages document')
    case 'doc':
    case 'docx':
      return t('Word document')
    case 'numbers':
      return t('Numbers spreadsheet')
    case 'xls':
    case 'xlsx':
      return t('Excel spreadsheet')
    case 'key':
      return t('Keynote presentation')
    case 'ppt':
    case 'pptx':
      return t('PowerPoint presentation')
    case 'jpg':
    case 'jpeg':
      return t('JPEG image')
    case 'png':
      return t('PNG image')
    case 'gif':
      return t('GIF image')
    case 'webp':
      return t('WebP image')
    case 'heic':
    case 'heif':
      return t('HEIC image')
    case 'mov':
      return t('QuickTime movie')
    case 'mp4':
    case 'm4v':
      return t('MPEG-4 movie')
    case 'm4a':
    case 'mp3':
    case 'wav':
    case 'aac':
      return t('Audio')
    case 'zip':
      return t('ZIP archive')
    default:
      return ext ? t('{extension} file', { extension: ext.toUpperCase() }) : t('Document')
  }
}

/** The app a kind opens with, for "Download it and open it with …"; null when there is no one app. */
export function appFor(extension: string | null): string | null {
  switch (extension) {
    case 'pages':
      return 'Pages'
    case 'numbers':
      return 'Numbers'
    case 'key':
      return 'Keynote'
    default:
      return null
  }
}
