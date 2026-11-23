import { describe, expect, it } from 'vitest'

import { passwordStrength } from './password'

describe('passwordStrength', () => {
  it('calls anything under 12 characters too short', () => {
    expect(passwordStrength('')).toBe(0)
    expect(passwordStrength('Ab1!Ab1!Ab1')).toBe(0)
  })

  it('counts characters, not UTF-16 units', () => {
    expect(passwordStrength('🔒🔑🔒🔑🔒🔑🔒🔑🔒🔑🔒')).toBe(0)
    expect(passwordStrength('🔒🔑🔒🔑🔒🔑🔒🔑🔒🔑🔒🔑')).toBeGreaterThan(0)
  })

  it('rates repeated and well-known passwords weak', () => {
    expect(passwordStrength('aaaaaaaaaaaaaaaa')).toBe(1)
    expect(passwordStrength('1234567890ab')).toBe(1)
    expect(passwordStrength('Password1234!')).toBeLessThanOrEqual(2)
  })

  it('rates a long passphrase of unrelated words well', () => {
    expect(passwordStrength('correct horse battery staple')).toBeGreaterThanOrEqual(3)
    expect(passwordStrength('Correct-Horse-Battery-Staple-42')).toBe(4)
  })
})
