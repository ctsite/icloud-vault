import { describe, expect, it } from 'vitest'

import { safeNext } from './next'

describe('safeNext', () => {
  it('keeps same-site paths and drops everything else', () => {
    expect(safeNext('/me?x=1')).toBe('/me?x=1')
    expect(safeNext(null)).toBe('/')
    expect(safeNext('https://example.com/')).toBe('/')
    expect(safeNext('//example.com/')).toBe('/')
    expect(safeNext('/\\example.com')).toBe('/')
  })
})
