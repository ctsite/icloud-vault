import { describe, expect, it } from 'vitest'

import { passwordStrength, passwordTooLong } from './password'

describe('passwordStrength', () => {
  it('says nothing before anything is typed, and calls short passwords weak', () => {
    expect(passwordStrength('')).toBe(0)
    expect(passwordStrength('a')).toBe(1)
    expect(passwordStrength('Ab1!Ab1')).toBe(1)
  })

  it('counts characters, not UTF-16 units', () => {
    expect(passwordStrength('🔒🔑🔒🔑🔒🔑🔒')).toBe(1)
    expect(passwordStrength('🔒')).toBe(1)
  })

  it('rates passwords under 12 characters fair at most', () => {
    expect(passwordStrength('Ab1!Cd2@Ef3')).toBe(2)
    expect(passwordStrength('Ab1!Cd2@Ef3#')).toBeGreaterThanOrEqual(2)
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

describe('passwordTooLong', () => {
  it('allows up to 1024 bytes of UTF-8', () => {
    expect(passwordTooLong('a'.repeat(1024))).toBe(false)
    expect(passwordTooLong('a'.repeat(1025))).toBe(true)
    // Three bytes each: 341 fit, 342 do not.
    expect(passwordTooLong('€'.repeat(341))).toBe(false)
    expect(passwordTooLong('€'.repeat(342))).toBe(true)
  })
})
