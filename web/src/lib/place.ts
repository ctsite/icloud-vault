/**
 * Place names in the website's language: the server sends each place in
 * every language it has (English, Traditional Chinese), and the page picks
 * the one it shows.
 */
import type { Language, PlaceName } from '@/api/types'
import { currentLanguage } from '@/i18n'

/** Whether a language shows places by their Chinese names. */
function chinese(language: Language): boolean {
  return /^zh(?:-|$)/i.test(language)
}

/**
 * A place's name in `language` (the website's by default): its two most
 * specific names (`short`, `Xinyi District, Taipei City`), or all of them
 * with the country (`full`). Null without a place.
 */
export function placeText(
  place: PlaceName | null | undefined,
  length: 'short' | 'full' = 'short',
  language?: Language,
): string | null {
  if (!place) return null
  const text = place[length]
  return chinese(language ?? currentLanguage()) ? text.zhHant : text.en
}
