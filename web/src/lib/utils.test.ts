import { describe, expect, it } from 'vitest'

import { cn } from './utils'

describe('cn', () => {
  it('merges conflicting utilities, last one wins', () => {
    expect(cn('px-2 text-sm', undefined, 'px-4')).toBe('text-sm px-4')
  })

  it('knows the project type scale is a font size, not a colour', () => {
    expect(cn('text-cap text-muted-foreground')).toBe('text-cap text-muted-foreground')
    expect(cn('text-sm', 'text-cap')).toBe('text-cap')
    expect(cn('text-micro text-st-ok')).toBe('text-micro text-st-ok')
  })

  it('knows the elevation utilities', () => {
    expect(cn('shadow-e1', 'shadow-e3')).toBe('shadow-e3')
  })
})
