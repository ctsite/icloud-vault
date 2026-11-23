/**
 * A password strength hint (not a policy: the server only enforces the
 * minimum length). Long passphrases score well; short or repetitive ones,
 * and well-known patterns, score low.
 */
export const minPasswordLength = 12

export type Strength = 0 | 1 | 2 | 3 | 4

/** 0 too short, 1 weak, 2 fair, 3 good, 4 strong. */
export function passwordStrength(password: string): Strength {
  const chars = Array.from(password)
  if (chars.length < minPasswordLength) return 0
  const lower = password.toLowerCase()
  if (/^(.)\1+$/.test(password) || /^(?:0123456789|1234567890|abcdefghij|qwertyuiop)/.test(lower)) {
    return 1
  }
  const unique = new Set(chars).size
  let score = 0
  if (chars.length >= 16) score += 1
  if (chars.length >= 20) score += 1
  const classes = [/[a-z]/, /[A-Z]/, /\d/, /[^A-Za-z0-9]/].filter((re) => re.test(password)).length
  if (classes >= 2) score += 1
  if (classes >= 3) score += 1
  const words = password
    .trim()
    .split(/[\s\-_.]+/)
    .filter((w) => w.length >= 3)
  if (words.length >= 3) score += 1
  if (unique < chars.length / 3) score -= 2
  if (/password|passwort|qwerty|123456|111111|abc123|letmein|admin/.test(lower)) score -= 2
  return Math.max(1, Math.min(4, score)) as Strength
}

export const strengthLevel = ['tooShort', 'weak', 'fair', 'good', 'strong'] as const
