/// <reference types="node" />
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

import { describe, expect, it } from 'vitest'

import { contrastRatio } from '@/lib/contrast'

/**
 * The colour tokens in index.css meet the contrast the design states
 * (text 4.5:1 or more, input borders and the focus ring 3:1 or more).
 */
// Tests run from web/ (the package root); CSS imports are emptied in tests.
const css = readFileSync(join(process.cwd(), 'src/styles/index.css'), 'utf8')

function block(selector: string): Record<string, string> {
  const start = css.indexOf(`${selector} {`)
  const body = css.slice(start, css.indexOf('}', start))
  const tokens: Record<string, string> = {}
  for (const match of body.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6})\s*;/gi)) {
    const [, name, value] = match
    if (name && value) tokens[name] = value
  }
  return tokens
}

const light = block(':root')
const dark = { ...light, ...block('.dark') }

function ratio(theme: Record<string, string>, fg: string, bg: string): number {
  const a = theme[fg]
  const b = theme[bg]
  if (!a || !b) throw new Error(`missing token ${a ? bg : fg}`)
  return contrastRatio(a, b)
}

// [foreground, background, minimum, stated light, stated dark]
const pairs: [string, string, number, number, number][] = [
  ['foreground', 'background', 4.5, 16.5, 15.3],
  ['muted-foreground', 'background', 4.5, 6.1, 7.8],
  ['faint-foreground', 'muted', 4.5, 4.8, 4.9],
  ['input', 'card', 3, 3.3, 3.5],
  ['primary-foreground', 'primary', 4.5, 6.3, 7.4],
  ['primary-soft-foreground', 'primary-soft', 4.5, 8.3, 8.7],
  ['ring', 'background', 3, 3.9, 8.1],
]

describe('colour tokens', () => {
  it.each(pairs)('%s on %s', (fg, bg, minimum, statedLight, statedDark) => {
    const l = ratio(light, fg, bg)
    const d = ratio(dark, fg, bg)
    expect(l).toBeGreaterThanOrEqual(minimum)
    expect(d).toBeGreaterThanOrEqual(minimum)
    // The ratios the design document gives, to one decimal.
    expect(l).toBeCloseTo(statedLight, 0)
    expect(d).toBeCloseTo(statedDark, 0)
  })

  it.each(['ok', 'sync', 'warn', 'err', 'off'])(
    'status %s text on its background is 5.3:1 or more',
    (tone) => {
      expect(ratio(light, `st-${tone}`, `st-${tone}-bg`)).toBeGreaterThanOrEqual(5.3)
      expect(ratio(dark, `st-${tone}`, `st-${tone}-bg`)).toBeGreaterThanOrEqual(5.3)
    },
  )

  it.each(['c-photos', 'c-files', 'c-cache', 'c-shared'])(
    'storage segment %s is 3:1 or more on the track',
    (name) => {
      expect(ratio(light, name, 'muted-2')).toBeGreaterThanOrEqual(3)
      expect(ratio(dark, name, 'muted-2')).toBeGreaterThanOrEqual(3)
    },
  )

  it('white avatar initials are 5.2:1 or more on every avatar colour', () => {
    for (const name of ['avatar-1', 'avatar-2', 'avatar-3', 'avatar-4']) {
      const colour = light[name]
      if (!colour) throw new Error(`missing ${name}`)
      expect(contrastRatio('#ffffff', colour)).toBeGreaterThanOrEqual(5.2)
    }
  })
})
