/**
 * Spacing between Chinese and Latin text around filled-in values.
 *
 * Chinese typesetting puts a space between Chinese characters and Latin
 * words or numbers, but none between Chinese characters. Whether a value
 * needs one depends on the value: a name may be "Ming Wang" or Chinese. So
 * translations are written with no space beside a placeholder, every
 * filled-in value is marked while it is interpolated, and the marks are
 * replaced here by a space where the characters on the two sides call for
 * one, or by nothing.
 *
 * No imports, so the end-to-end tests use the same rule.
 */

/** Marks the start and the end of a filled-in value (private-use characters). */
export const valueStart = String.fromCharCode(0xe000)
export const valueEnd = String.fromCharCode(0xe001)

/** Wraps a value as the interpolation's escape function. */
export function markValue(value: unknown): string {
  return `${valueStart}${String(value)}${valueEnd}`
}

const chinese =
  /[\p{Script=Han}\p{Script=Bopomofo}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u
const latin = /[\p{Script=Latin}\p{Script=Greek}\p{Script=Cyrillic}\p{Nd}]/u

function kind(char: string | undefined): 'chinese' | 'latin' | 'other' {
  if (char === undefined) return 'other'
  if (chinese.test(char)) return 'chinese'
  if (latin.test(char)) return 'latin'
  return 'other'
}

/** Whether a space belongs between these two characters. */
function wantsSpace(before: string | undefined, after: string | undefined): boolean {
  const a = kind(before)
  const b = kind(after)
  return (a === 'chinese' && b === 'latin') || (a === 'latin' && b === 'chinese')
}

/** Languages written without spaces between words, which get spaces only beside Latin text. */
export function spacesBesideLatin(language: string): boolean {
  return /^(zh|ja)\b/i.test(language)
}

/**
 * The tags of a translation's elements (`<b>`, `</strong>`, `<0>`): no text
 * of their own, so the spacing looks past them to the characters around.
 */
const leadingTags = /^(?:<\/?[A-Za-z0-9]+>)+/
const trailingTags = /(?:<\/?[A-Za-z0-9]+>)+$/

/**
 * Removes the value marks. In Chinese (`spaced`), a mark becomes a space when
 * the value meets Chinese text on one side and a Latin word or number on the
 * other, unless a space is already there. An element around the value (a
 * name in bold) doesn't hide what is on its other side.
 */
export function resolveValueMarks(text: string, spaced: boolean): string {
  if (!text.includes(valueStart) && !text.includes(valueEnd)) return text
  if (!spaced) return text.replaceAll(valueStart, '').replaceAll(valueEnd, '')
  const marks = new RegExp(`[${valueStart}${valueEnd}]`, 'g')
  let out = ''
  let index = 0
  while (index < text.length) {
    const char = text[index] ?? ''
    if (char !== valueStart && char !== valueEnd) {
      out += char
      index += 1
      continue
    }
    const before = Array.from(out.replace(trailingTags, '')).at(-1)
    const rest = text.slice(index + 1).replace(marks, '')
    const after = Array.from(rest.replace(leadingTags, ''))[0]
    index += 1
    if (before === ' ' || after === ' ' || !wantsSpace(before, after)) continue
    // The space goes outside the element: before its opening tag, after its closing one.
    if (char === valueStart) {
      const tags = trailingTags.exec(out)?.[0] ?? ''
      out = `${out.slice(0, out.length - tags.length)} ${tags}`
    } else {
      const tags = leadingTags.exec(text.slice(index))?.[0] ?? ''
      out += `${tags} `
      index += tags.length
    }
  }
  return out
}

/** Fills `{placeholders}` from `values` with the same spacing as the website. */
export function fillPlaceholders(
  text: string,
  values: Record<string, string | number>,
  language: string,
): string {
  const marked = text.replace(/\{(\w+)\}/g, (whole, name: string) =>
    name in values ? markValue(values[name]) : whole,
  )
  return resolveValueMarks(marked, spacesBesideLatin(language))
}
