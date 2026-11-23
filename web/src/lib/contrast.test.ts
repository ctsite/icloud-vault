import { describe, expect, it } from 'vitest'

import { contrastRatio } from './contrast'

describe('contrastRatio', () => {
  it('is 21 for black on white and 1 for a colour on itself', () => {
    expect(contrastRatio('#000000', '#ffffff')).toBeCloseTo(21, 5)
    expect(contrastRatio('#1d6b65', '#1d6b65')).toBe(1)
  })

  it('reads short hex as minified CSS writes it', () => {
    expect(contrastRatio('#fff', '#000')).toBeCloseTo(21, 5)
  })

  it('rejects other colour syntaxes', () => {
    expect(() => contrastRatio('rgb(0 0 0)', '#fff')).toThrow()
  })
})
