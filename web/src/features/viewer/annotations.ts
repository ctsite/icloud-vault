/**
 * Reads what integrations wrote about an item (annotations) into what the
 * info panel shows: the shapes the contract names (`labels`, `description`,
 * `faces`, `objects`; docs/api/viewer.md), and anything else as JSON.
 */
import type { Annotation, PhotoPerson } from '@/api/types'

export interface Box {
  x: number
  y: number
  width: number
  height: number
}

export interface ShownBox {
  box: Box
  /** A face's name or an object's label. */
  label: string | null
}

export interface ShownAnnotation {
  id: string
  source: string
  namespace: string
  updatedAt: string
  labels: string[]
  description: string | null
  faces: ShownBox[]
  objects: ShownBox[]
  /** What the website does not know how to show, as JSON (null when nothing is left). */
  other: unknown
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

const fraction = (n: unknown): n is number => typeof n === 'number' && n >= 0 && n <= 1

/** A box in fractions of the photo, or null when it is not one. */
export function readBox(value: unknown): Box | null {
  if (!isRecord(value)) return null
  const { x, y, width, height } = value
  if (!fraction(x) || !fraction(y) || !fraction(width) || !fraction(height)) return null
  if (width === 0 || height === 0) return null
  return { x, y, width: Math.min(width, 1 - x), height: Math.min(height, 1 - y) }
}

function readBoxes(value: unknown, labelKey: 'name' | 'label'): ShownBox[] | null {
  if (!Array.isArray(value)) return null
  const out: ShownBox[] = []
  for (const entry of value) {
    if (!isRecord(entry)) return null
    const box = readBox(entry.box)
    if (!box) return null
    const label = entry[labelKey]
    out.push({ box, label: typeof label === 'string' && label ? label : null })
  }
  return out
}

export function readAnnotation(annotation: Annotation): ShownAnnotation {
  const shown: ShownAnnotation = {
    id: annotation.id,
    source: annotation.source || annotation.namespace,
    namespace: annotation.namespace,
    updatedAt: annotation.updatedAt,
    labels: [],
    description: null,
    faces: [],
    objects: [],
    other: null,
  }
  const body = annotation.body
  if (!isRecord(body)) {
    shown.other = body ?? null
    return shown
  }
  const rest: Record<string, unknown> = {}
  for (const [key, value] of Object.entries(body)) {
    if (
      key === 'labels' &&
      Array.isArray(value) &&
      value.every((v): v is string => typeof v === 'string')
    ) {
      shown.labels = value.filter((v) => v.trim() !== '')
    } else if (key === 'description' && typeof value === 'string') {
      shown.description = value
    } else if (key === 'faces' && readBoxes(value, 'name')) {
      shown.faces = readBoxes(value, 'name') ?? []
    } else if (key === 'objects' && readBoxes(value, 'label')) {
      shown.objects = readBoxes(value, 'label') ?? []
    } else {
      rest[key] = value
    }
  }
  shown.other = Object.keys(rest).length > 0 ? rest : null
  return shown
}

/** The boxes an annotation can draw on the photo. */
export function boxesOf(annotation: ShownAnnotation): ShownBox[] {
  return [...annotation.faces, ...annotation.objects]
}

/** What the people's boxes are shown under, beside the annotations' ids. */
export const PEOPLE_BOXES = 'icloud-people'

/** The faces of the named people in a photo, from iCloud, labelled with their names. */
export function peopleBoxes(people: readonly PhotoPerson[] | undefined): ShownBox[] {
  return (people ?? []).flatMap((p) => {
    const box = readBox(p.box)
    return box ? [{ box, label: p.name }] : []
  })
}
