/**
 * Passwords: the one rule and a strength hint. Any password that is not
 * empty is accepted, up to 1024 bytes (UTF-8), the server's technical limit;
 * the strength is advice only and never blocks. Long passphrases score
 * well; short or repetitive ones, and well-known patterns, score low.
 */
export const maxPasswordBytes = 1024

/** Whether a password is over the server's limit of 1024 bytes. */
export function passwordTooLong(password: string): boolean {
  return new TextEncoder().encode(password).length > maxPasswordBytes
}

export type Strength = 0 | 1 | 2 | 3 | 4

/** 0 nothing typed yet, 1 weak, 2 fair, 3 good, 4 strong. */
export function passwordStrength(password: string): Strength {
  const chars = Array.from(password)
  if (chars.length === 0) return 0
  if (chars.length < 8) return 1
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
  // Under 12 characters, a password is at most fair however it is made.
  const most = chars.length < 12 ? 2 : 4
  return Math.max(1, Math.min(most, score)) as Strength
}
