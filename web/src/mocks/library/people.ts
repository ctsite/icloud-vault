/**
 * The people of the mock's libraries, as iCloud gives them: three named
 * people per account (made-up names, some in Chinese, from a small pool),
 * one nobody named, and who is in which photo, with where their faces are
 * on the picture as shown. A photo edited after its faces were found on the
 * original has no boxes (the server draws them only on the version they
 * belong to). Deterministic from the item, on a seed of its own, so the
 * rest of the mock's metadata stays as it was.
 */
import { hash, random, type GeneratedItem } from './generate'
import type { Box } from './metadata'

export interface MockPerson {
  /** `<account>~p<n>`. */
  id: string
  accountId: string
  /** Null for the person nobody named. */
  name: string | null
  /** Which of the account's people (a bit of the search index). */
  n: number
}

/** Made-up names: Chen Meiling and Wang Daming in Chinese, Grandma (a display name). */
const pool = [
  '\u9673\u7f8e\u73b2',
  'Leo Wang',
  '\u963f\u5b24',
  'Ada Lin',
  '\u738b\u5927\u660e',
  'Sam Chen',
] as const

/** Each account's people: three names from the pool, and one nobody named. */
export function peopleOfAccount(accountId: string): MockPerson[] {
  const start = hash(`${accountId}:people`) % pool.length
  const named = [0, 1, 2].map((i) => pool[(start + i * 2) % pool.length] ?? 'Leo Wang')
  return [...named, null].map((name, n) => ({
    id: `${accountId}~p${String(n)}`,
    accountId,
    name,
    n,
  }))
}

/** A person by id, when the id is one of an account's people. */
export function personById(id: string): MockPerson | null {
  const match = /^(.+)~p(\d)$/.exec(id)
  if (!match) return null
  return peopleOfAccount(match[1] ?? '').find((p) => p.n === Number(match[2])) ?? null
}

export interface MockFace {
  person: MockPerson
  /** Null on a photo edited since its faces were found. */
  box: Box | null
}

const round = (n: number) => Math.round(n * 10_000) / 10_000

/**
 * Who is in an item: about a third of the photos (not screenshots or
 * videos) show one to three of the account's people, side by side.
 */
export function facesOf(item: GeneratedItem, edited: boolean): MockFace[] {
  if (item.kind !== 'photo' || item.flags.includes('screenshot')) return []
  const r = random(hash(`${item.id}:people`))
  if (r() >= 0.34) return []
  const people = peopleOfAccount(item.accountId)
  const count = 1 + Math.floor(r() * 3)
  const first = Math.floor(r() * people.length)
  // Found on the original and edited since: about one in three edited photos.
  const boxed = !edited || r() < 0.66
  const longer = Math.max(item.width, item.height)
  return Array.from({ length: count }, (_, i) => {
    const person = people[(first + i) % people.length] ?? people[0]
    const size = 0.09 + r() * 0.05
    const width = (size * longer) / item.width
    const height = (size * longer) / item.height
    const x = Math.min(1 - width, 0.08 + i * 0.3 + r() * 0.1)
    const y = Math.min(1 - height, 0.15 + r() * 0.2)
    return {
      person: person ?? { id: '', accountId: item.accountId, name: null, n: 0 },
      box: boxed ? { x: round(x), y: round(y), width: round(width), height: round(height) } : null,
    }
  })
}

/** Whether a search word finds a name: a word of it starts with it, or (Chinese) it is in it. */
export function nameFits(name: string, word: string): boolean {
  const lower = name.toLowerCase()
  return (
    lower
      .split(/[^\p{L}\p{N}]+/u)
      .filter(Boolean)
      .some((t) => t.startsWith(word)) ||
    (/[\u3400-\u9fff\uf900-\ufaff]/.test(word) && lower.includes(word))
  )
}

/** A person's avatar: a drawing of a face in a colour of their own. */
export function avatarSvg(person: MockPerson): string {
  const hue = hash(person.id) % 360
  return `<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256"><rect width="256" height="256" fill="hsl(${String(hue)} 35% 72%)"/><circle cx="128" cy="104" r="52" fill="hsl(${String(hue)} 30% 40%)"/><path d="M40 256c8-58 44-88 88-88s80 30 88 88z" fill="hsl(${String(hue)} 30% 40%)"/></svg>`
}

/** Where a person's avatar is, with its version. */
export function avatarUrl(person: MockPerson): string {
  return `/api/v1/people/${encodeURIComponent(person.id)}/avatar?v=1`
}
