/**
 * Made-up annotations of a mock library item: what an integration wrote back
 * (the "Scene tags" token of the integrations mock, namespace `scene-tags`,
 * for Ming's and Meiling's accounts). Deterministic from the item, so the
 * viewer's info and search agree. Labels are English, as all mock data.
 */
import { hash, random, type GeneratedItem } from './generate'

/** An integration that writes annotations: its namespace, the token's name and its accounts. */
export interface MockAnnotationSource {
  namespace: string
  name: string
  accounts: readonly string[]
}

export const annotationSources: readonly MockAnnotationSource[] = [
  { namespace: 'scene-tags', name: 'Scene tags', accounts: ['a_ming', 'a_meiling'] },
]

/** Every label the scene tagger uses (at most 32: search keeps them as bits). */
export const sceneLabels = [
  'beach',
  'coast',
  'sea',
  'mountain',
  'forest',
  'sunset',
  'sky',
  'city',
  'street',
  'night',
  'food',
  'cat',
  'dog',
  'garden',
  'flower',
  'snow',
  'people',
  'child',
] as const

export interface MockAnnotation {
  namespace: string
  /** The annotation's body: labels with the tagger's confidence. */
  body: { labels: { name: string; confidence: number }[] }
}

/** The annotations of an item, grouped by source (empty for most videos and screenshots). */
export function annotationsOf(item: GeneratedItem): MockAnnotation[] {
  const out: MockAnnotation[] = []
  for (const source of annotationSources) {
    if (!source.accounts.includes(item.accountId)) continue
    if (item.kind !== 'photo' || item.flags.includes('screenshot')) continue
    const r = random(hash(`${item.id}:${source.namespace}`))
    if (r() >= 0.55) continue
    const count = 1 + Math.floor(r() * 3)
    const labels: { name: string; confidence: number }[] = []
    for (let i = 0; i < count; i += 1) {
      const name = sceneLabels[Math.floor(r() * sceneLabels.length)] ?? 'sky'
      if (labels.some((label) => label.name === name)) continue
      labels.push({ name, confidence: Math.round((0.62 + r() * 0.37) * 100) / 100 })
    }
    out.push({ namespace: source.namespace, body: { labels } })
  }
  return out
}
