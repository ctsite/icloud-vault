/**
 * Translations. The English text written at each call site is the key:
 * `t('Sign in')`, `t('{count} items', { count, defaultValue_one: '{count} item' })`,
 * `t('Open', { context: 'status' })`. English needs no file; a missing
 * translation shows the key, so English always works.
 *
 * Every other language is one JSON file in ./locales named by its language
 * tag (zh-TW.json), mapping English text to the translation. Keys with a
 * context are `<English>_<context>`; plural forms, where a language has
 * more than one, are `<English>_one`, `<English>_other`, …; the entry
 * `@language` is the language's own name. Adding a file adds the language.
 */
import i18n from 'i18next'
import { initReactI18next } from 'react-i18next'

import { markValue, resolveValueMarks, spacesBesideLatin } from './spacing'

export const productName = 'Vault for iCloud'
export const sourceLanguage = 'en'

type Catalog = Record<string, string>

const files = import.meta.glob<Catalog>('./locales/*.json', { eager: true, import: 'default' })

const catalogs: Record<string, Catalog> = {}
for (const [path, catalog] of Object.entries(files)) {
  const tag = /([\w-]+)\.json$/.exec(path)?.[1]
  if (tag) catalogs[tag] = catalog
}

/** Every language the website can show: English, then each translation file. */
export const languages: readonly string[] = [sourceLanguage, ...Object.keys(catalogs).sort()]

export function isLanguage(value: unknown): value is string {
  return typeof value === 'string' && languages.includes(value)
}

/** A language's name in that language ("English", and the `@language` entry of its file). */
export function nativeName(language: string): string {
  if (language === sourceLanguage) return 'English'
  return catalogs[language]?.['@language'] ?? language
}

const traditionalChinese = /^zh-(hant|tw|hk|mo)\b/i

/**
 * The best language for a browser's preferences: an exact match, then the
 * same language in another region (en-GB → en); Chinese only when the browser
 * asks for Traditional Chinese. Null when nothing matches.
 */
export function matchLanguage(tags: readonly string[]): string | null {
  for (const tag of tags) {
    const lower = tag.toLowerCase()
    const exact = languages.find((language) => language.toLowerCase() === lower)
    if (exact) return exact
    const base = lower.split('-')[0] ?? lower
    if (base === 'zh') {
      if (traditionalChinese.test(lower)) {
        const hant = languages.find((language) => /^zh-(hant|tw)/i.test(language))
        if (hant) return hant
      }
      continue
    }
    const sameLanguage = languages.find(
      (language) =>
        language.toLowerCase() === base || language.toLowerCase().startsWith(`${base}-`),
    )
    if (sameLanguage) return sameLanguage
  }
  return null
}

const storageKey = 'icloud-vault.language'

function readStored(): string | null {
  try {
    const value = window.localStorage.getItem(storageKey)
    return isLanguage(value) ? value : null
  } catch {
    return null
  }
}

/** The language saved on this device, if any. */
export function storedLanguage(): string | null {
  return readStored()
}

/** The language for a preference: the choice, else the browser's, else English. */
export function languageFor(preference: string | null): string {
  if (preference && isLanguage(preference)) return preference
  return matchLanguage(navigator.languages) ?? sourceLanguage
}

/** The saved choice on this device, else the browser's languages, else English. */
export function initialLanguage(): string {
  return readStored() ?? languageFor(null)
}

/** Remembers the language on this device, so the sign-in page uses it before anyone signs in. */
export function rememberLanguage(language: string | null): void {
  try {
    if (language) window.localStorage.setItem(storageKey, language)
    else window.localStorage.removeItem(storageKey)
  } catch {
    // Storage may be unavailable; the choice then lasts for this page only.
  }
}

const resources = Object.fromEntries(
  Object.entries(catalogs).map(([language, catalog]) => [language, { translation: catalog }]),
)

const valueSpacing = {
  type: 'postProcessor',
  name: 'valueSpacing',
  process(
    value: string,
    _key: string | string[],
    options: { lng?: string },
    translator: { language?: string },
  ) {
    return resolveValueMarks(
      value,
      spacesBesideLatin(options.lng ?? translator.language ?? sourceLanguage),
    )
  },
} as const

void i18n
  .use(initReactI18next)
  .use(valueSpacing)
  .init({
    resources,
    lng: typeof window === 'undefined' ? sourceLanguage : initialLanguage(),
    // A missing translation shows the English key itself.
    fallbackLng: false,
    supportedLngs: [...languages],
    keySeparator: false,
    nsSeparator: false,
    returnEmptyString: false,
    returnNull: false,
    // Every filled-in value is marked, and the marks become a space or nothing
    // by the characters around them (spacing.ts). React escapes the text itself.
    interpolation: { prefix: '{', suffix: '}', escapeValue: true, escape: markValue },
    postProcess: [valueSpacing.name],
    react: { useSuspense: false },
  })

function applyDocumentLanguage(language: string): void {
  if (typeof document !== 'undefined') document.documentElement.lang = language
}
applyDocumentLanguage(i18n.language)
i18n.on('languageChanged', applyDocumentLanguage)

export function currentLanguage(): string {
  return isLanguage(i18n.language) ? i18n.language : sourceLanguage
}

export default i18n
