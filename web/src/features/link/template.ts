/**
 * The file layout template, as the sync engine reads it: a relative path whose
 * parts may hold fields in braces, such as `{yyyy}/{mm}/{dd}/{filename}`.
 * The same rules as the engine, so the website can say what is wrong while
 * the person types and show where files would go.
 */

export const templateFields = [
  'yyyy',
  'yy',
  'mm',
  'dd',
  'hh',
  'mi',
  'ss',
  'filename',
  'name',
  'ext',
  'album',
  'account',
  'media',
  'id',
] as const

export type TemplateField = (typeof templateFields)[number]

export const defaultTemplate = '{yyyy}/{mm}/{dd}/{filename}'

/** Why a template can't be used. */
export type TemplateProblem =
  | { kind: 'empty' }
  | { kind: 'absolute' }
  | { kind: 'empty_folder' }
  | { kind: 'unclosed' }
  | { kind: 'unopened' }
  | { kind: 'unknown_field'; field: string }
  | { kind: 'dots' }
  | { kind: 'too_deep' }
  | { kind: 'no_file_name' }

type Part = { text: string } | { field: TemplateField }

export type ParsedTemplate =
  { ok: true; segments: Part[][] } | { ok: false; problem: TemplateProblem }

const maxSegments = 12

function isField(word: string): word is TemplateField {
  return (templateFields as readonly string[]).includes(word)
}

export function parseTemplate(source: string): ParsedTemplate {
  const fail = (problem: TemplateProblem): ParsedTemplate => ({ ok: false, problem })
  const trimmed = source.trim()
  if (!trimmed) return fail({ kind: 'empty' })
  if (trimmed.startsWith('/') || trimmed.includes('\\')) return fail({ kind: 'absolute' })
  const segments: Part[][] = []
  for (const raw of trimmed.split('/')) {
    if (!raw) return fail({ kind: 'empty_folder' })
    const parts: Part[] = []
    let rest = raw
    while (rest) {
      const open = rest.indexOf('{')
      if (open === 0) {
        const close = rest.indexOf('}')
        if (close < 0) return fail({ kind: 'unclosed' })
        const word = rest.slice(1, close)
        if (!isField(word)) return fail({ kind: 'unknown_field', field: word })
        parts.push({ field: word })
        rest = rest.slice(close + 1)
      } else {
        const text = open < 0 ? rest : rest.slice(0, open)
        if (text.includes('}')) return fail({ kind: 'unopened' })
        parts.push({ text })
        rest = open < 0 ? '' : rest.slice(open)
      }
    }
    if (parts.every((p) => 'text' in p && p.text.replace(/[. ]/g, '') === '')) {
      return fail({ kind: 'dots' })
    }
    segments.push(parts)
  }
  if (segments.length > maxSegments) return fail({ kind: 'too_deep' })
  const last = segments.at(-1) ?? []
  if (!last.some((p) => 'field' in p && (p.field === 'filename' || p.field === 'name'))) {
    return fail({ kind: 'no_file_name' })
  }
  return { ok: true, segments }
}

/** A made-up item, to show where its file would go. */
export interface SampleItem {
  /** Local capture time, `YYYY-MM-DDTHH:MM:SS`. */
  takenAt: string
  fileName: string
  album: string | null
  media: 'photo' | 'video' | 'live'
  /** Eight hex digits that stand for the item's id. */
  id: string
}

/** The two items the mockups show: a HEIC from today's sample date and an older JPEG. */
export const sampleItems: readonly SampleItem[] = [
  {
    takenAt: '2026-11-23T09:41:07',
    fileName: 'IMG_5012.HEIC',
    album: 'Family',
    media: 'live',
    id: '3f9c2a71',
  },
  {
    takenAt: '2025-08-10T18:02:33',
    fileName: 'IMG_3301.JPG',
    album: null,
    media: 'photo',
    id: 'b81d04e6',
  },
]

/** Characters a file name can't hold on the folders' file systems (SMB shares). */
function safe(text: string): string {
  // eslint-disable-next-line no-control-regex
  return text.replace(/[<>:"|?*\u0000-\u001f]/g, '_').trim() || '_'
}

/** Where an item's original would go, relative to the backup folder. */
export function renderTemplate(
  template: Extract<ParsedTemplate, { ok: true }>,
  item: SampleItem,
  account: string,
): string {
  const [date = '', time = ''] = item.takenAt.split('T')
  const [y = '1970', mo = '01', d = '01'] = date.split('-')
  const [h = '00', mi = '00', s = '00'] = time.split(':')
  const dot = item.fileName.lastIndexOf('.')
  const stem = dot > 0 ? item.fileName.slice(0, dot) : item.fileName
  const ext = dot > 0 ? item.fileName.slice(dot + 1) : ''
  const values: Record<TemplateField, string> = {
    yyyy: y,
    yy: y.slice(-2),
    mm: mo,
    dd: d,
    hh: h,
    mi,
    ss: s,
    filename: item.fileName,
    name: stem,
    ext,
    album: item.album ?? 'Unsorted',
    account,
    media: item.media,
    id: item.id,
  }
  return template.segments
    .map((parts) =>
      safe(
        parts.map((p) => ('text' in p ? p.text : values[p.field].replace(/[/\\]/g, '_'))).join(''),
      ),
    )
    .join('/')
}
