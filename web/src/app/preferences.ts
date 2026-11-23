import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'

import { useSession, useUpdatePreferences } from '@/api/queries'
import type { Language, ThemePreference } from '@/api/types'
import {
  defaultLanguage,
  initialLanguage,
  matchLanguage,
  rememberLanguage,
  storedLanguage,
} from '@/i18n'
import { getThemePreference, setThemePreference } from '@/lib/theme'

/** The language to show for a preference: the choice, else the browser's, else Chinese. */
export function languageFor(preference: Language | null): Language {
  return preference ?? matchLanguage(navigator.languages) ?? defaultLanguage
}

/** Applies the signed-in user's saved theme and language when they sign in. */
export function usePreferenceSync(): void {
  const { i18n } = useTranslation()
  const preferences = useSession().data?.user?.preferences
  const theme = preferences?.theme
  const language = preferences ? preferences.language : undefined
  useEffect(() => {
    if (theme && theme !== getThemePreference()) setThemePreference(theme)
  }, [theme])
  useEffect(() => {
    if (language === undefined) return
    // No saved preference: keep a language picked on this device (on the
    // sign-in page, say), else follow the browser.
    if (language === null) {
      const next = storedLanguage() ?? languageFor(null)
      if (next !== i18n.language) void i18n.changeLanguage(next)
      return
    }
    rememberLanguage(language)
    if (language !== i18n.language) void i18n.changeLanguage(language)
  }, [language, i18n])
}

/** Changes the theme now, and saves it for the user when signed in. */
export function useSetTheme(): (theme: ThemePreference) => void {
  const signedIn = !!useSession().data?.user
  const update = useUpdatePreferences()
  return (theme) => {
    setThemePreference(theme)
    if (signedIn) update.mutate({ theme })
  }
}

/** Changes the language now (null: follow the browser), and saves it when signed in. */
export function useSetLanguage(): (language: Language | null) => void {
  const { i18n } = useTranslation()
  const signedIn = !!useSession().data?.user
  const update = useUpdatePreferences()
  return (language) => {
    rememberLanguage(language)
    void i18n.changeLanguage(languageFor(language))
    if (signedIn) update.mutate({ language })
  }
}

export { initialLanguage }
