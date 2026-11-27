import { describe, expect, it } from 'vitest'

import { parseTemplate, renderTemplate, sampleItems } from './template'

function problem(source: string) {
  const parsed = parseTemplate(source)
  return parsed.ok ? null : parsed.problem
}

describe('the file layout template', () => {
  it('accepts the default and shows where the drawn examples go', () => {
    const parsed = parseTemplate('{yyyy}/{mm}/{dd}/{filename}')
    if (!parsed.ok) throw new Error('the default must parse')
    expect(sampleItems.map((item) => renderTemplate(parsed, item, "Hua's iCloud"))).toEqual([
      '2026/11/23/IMG_5012.HEIC',
      '2025/08/10/IMG_3301.JPG',
    ])
  })

  it('fills every field the engine knows', () => {
    const parsed = parseTemplate('{account}/{yy}-{hh}{mi}{ss}/{album}/{media}/{id}-{name}.{ext}')
    if (!parsed.ok) throw new Error('must parse')
    const [, jpeg] = sampleItems
    if (!jpeg) throw new Error('two samples')
    expect(renderTemplate(parsed, jpeg, 'Hua/Family')).toBe(
      'Hua_Family/25-180233/Unsorted/photo/b81d04e6-IMG_3301.JPG',
    )
  })

  it('refuses what the engine refuses, saying why', () => {
    expect(problem('  ')).toEqual({ kind: 'empty' })
    expect(problem('/icloud/{filename}')).toEqual({ kind: 'absolute' })
    expect(problem('a\\{filename}')).toEqual({ kind: 'absolute' })
    expect(problem('{yyyy}//{filename}')).toEqual({ kind: 'empty_folder' })
    expect(problem('{yyyy/{filename}')).toEqual({ kind: 'unclosed' })
    expect(problem('yyyy}/{filename}')).toEqual({ kind: 'unopened' })
    expect(problem('{year}/{filename}')).toEqual({ kind: 'unknown_field', field: 'year' })
    expect(problem('../{filename}')).toEqual({ kind: 'dots' })
    expect(problem('{yyyy}/{mm}')).toEqual({ kind: 'no_file_name' })
    expect(problem(`${'a/'.repeat(12)}{name}`)).toEqual({ kind: 'too_deep' })
    expect(problem('{yyyy}/{name}')).toBeNull()
  })
})
