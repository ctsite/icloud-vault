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

import languageNames from 'virtual:language-names'

export const productName = 'Vault for iCloud'
export const sourceLanguage = 'en'

type Catalog = Record<string, string>

/**
 * Each translation file is its own chunk, loaded when its language is used:
 * English (the source) needs none, and nobody downloads a language they do
 * not read. Their names come from `virtual:language-names` (read at build).
 */
const loaders: Record<string, () => Promise<Catalog>> = {}
for (const [path, load] of Object.entries(
  import.meta.glob<Catalog>('./locales/*.json', { import: 'default' }),
)) {
  const tag = /([\w-]+)\.json$/.exec(path)?.[1]
  if (tag) loaders[tag] = load
}

/** Every language the website can show: English, then each translation file. */
export const languages: readonly string[] = [sourceLanguage, ...Object.keys(loaders).sort()]

export function isLanguage(value: unknown): value is string {
  return typeof value === 'string' && languages.includes(value)
}

/** A language's name in that language ("English", and the `@language` entry of its file). */
export function nativeName(language: string): string {
  if (language === sourceLanguage) return 'English'
  return languageNames[language] ?? language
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

const loading = new Map<string, Promise<void>>()

/** Loads a language's translations once (English needs none). */
export function loadLanguage(language: string): Promise<void> {
  const load = loaders[language]
  if (!load || i18n.hasResourceBundle(language, 'translation')) return Promise.resolve()
  let pending = loading.get(language)
  if (!pending) {
    pending = load().then((catalog) => {
      i18n.addResourceBundle(language, 'translation', catalog)
    })
    loading.set(language, pending)
  }
  return pending
}

/** Shows the website in a language, loading its translations first. */
export async function switchLanguage(language: string): Promise<void> {
  await loadLanguage(language)
  if (i18n.language !== language) await i18n.changeLanguage(language)
}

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
    resources: {},
    // English first; the chosen language is loaded and switched to before the first render.
    lng: sourceLanguage,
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
    // Outside production, a text with no translation in the language shown is
    // a warning on the console (which fails the end-to-end tests): it catches
    // what the source check cannot see, such as a message the server sends.
    saveMissing: import.meta.env.DEV || import.meta.env.MODE === 'e2e',
    saveMissingTo: 'current',
    missingKeyHandler: (languages, _namespace, key) => {
      const language = languages[0]
      if (language && language !== sourceLanguage) {
        console.warn(`missing translation (${language}): ${JSON.stringify(key)}`)
      }
    },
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
