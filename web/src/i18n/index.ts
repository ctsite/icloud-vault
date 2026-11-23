import i18n from 'i18next'
import { initReactI18next } from 'react-i18next'

import en from './locales/en.json'
import zhTW from './locales/zh-TW.json'

export const languages = ['zh-TW', 'en'] as const
export type Language = (typeof languages)[number]
export const defaultLanguage: Language = 'zh-TW'

const storageKey = 'icloud-vault.language'

export function isLanguage(value: unknown): value is Language {
  return typeof value === 'string' && (languages as readonly string[]).includes(value)
}

/** Maps a browser language tag to one of ours: any Chinese to zh-TW, English to en. */
export function matchLanguage(tags: readonly string[]): Language | null {
  for (const tag of tags) {
    const lower = tag.toLowerCase()
    if (lower.startsWith('zh')) return 'zh-TW'
    if (lower.startsWith('en')) return 'en'
  }
  return null
}

/** The language saved on this device, if any. */
export function storedLanguage(): Language | null {
  return readStored()
}

function readStored(): Language | null {
  try {
    const value = window.localStorage.getItem(storageKey)
    return isLanguage(value) ? value : null
  } catch {
    return null
  }
}

/** The saved choice, else the browser's languages, else Traditional Chinese. */
export function initialLanguage(): Language {
  return readStored() ?? matchLanguage(navigator.languages) ?? defaultLanguage
}

/** Remembers the language on this device, so the sign-in page uses it before anyone signs in. */
export function rememberLanguage(language: Language | null): void {
  try {
    if (language) window.localStorage.setItem(storageKey, language)
    else window.localStorage.removeItem(storageKey)
  } catch {
    // Storage may be unavailable; the choice then lasts for this page only.
  }
}

export const resources = {
  'zh-TW': { translation: zhTW },
  en: { translation: en },
} as const

void i18n.use(initReactI18next).init({
  resources,
  lng: typeof window === 'undefined' ? defaultLanguage : initialLanguage(),
  fallbackLng: defaultLanguage,
  supportedLngs: [...languages],
  interpolation: { escapeValue: false },
  returnNull: false,
  react: { useSuspense: false },
})

function applyDocumentLanguage(language: string): void {
  if (typeof document !== 'undefined') document.documentElement.lang = language
}
applyDocumentLanguage(i18n.language)
i18n.on('languageChanged', applyDocumentLanguage)

export function currentLanguage(): Language {
  return isLanguage(i18n.language) ? i18n.language : defaultLanguage
}

export default i18n
