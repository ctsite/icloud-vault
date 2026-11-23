import { useSyncExternalStore } from 'react'

import type { ThemePreference } from '@/api/types'

/**
 * Light, dark or follow the system. /theme-init.js applies the saved choice
 * before the first paint; this module keeps it applied afterwards and follows
 * the system while the choice is "system".
 */
const storageKey = 'icloud-vault.theme'
const darkQuery = '(prefers-color-scheme: dark)'
const themeColor = { light: '#F7F8F8', dark: '#131617' } as const

function isPreference(value: unknown): value is ThemePreference {
  return value === 'system' || value === 'light' || value === 'dark'
}

function readStored(): ThemePreference {
  try {
    const value = window.localStorage.getItem(storageKey)
    return isPreference(value) ? value : 'system'
  } catch {
    return 'system'
  }
}

let preference: ThemePreference = typeof window === 'undefined' ? 'system' : readStored()
/** A colour that replaces the theme's in the browser's title or status bar (the black viewer). */
let colorOverride: string | null = null
const listeners = new Set<() => void>()

export function resolveTheme(choice: ThemePreference): 'light' | 'dark' {
  if (choice !== 'system') return choice
  return window.matchMedia(darkQuery).matches ? 'dark' : 'light'
}

function apply() {
  const resolved = resolveTheme(preference)
  const root = document.documentElement
  root.classList.toggle('dark', resolved === 'dark')
  root.style.colorScheme = resolved
  document
    .querySelector('meta[name="theme-color"]')
    ?.setAttribute('content', colorOverride ?? themeColor[resolved])
}

/**
 * Colours the browser's title or status bar (`theme-color`) while a page
 * needs its own, such as the black viewer; null gives it back to the theme.
 */
export function setThemeColorOverride(color: string | null): void {
  colorOverride = color
  apply()
}

/** Sets the theme on this device (the server keeps the signed-in user's choice too). */
export function setThemePreference(next: ThemePreference): void {
  preference = next
  try {
    window.localStorage.setItem(storageKey, next)
  } catch {
    // The choice then lasts for this page only.
  }
  apply()
  for (const listener of listeners) listener()
}

export function getThemePreference(): ThemePreference {
  return preference
}

if (typeof window !== 'undefined') {
  window.matchMedia(darkQuery).addEventListener('change', () => {
    if (preference === 'system') {
      apply()
      for (const listener of listeners) listener()
    }
  })
}

export function useThemePreference(): ThemePreference {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    () => preference,
    () => 'system' as const,
  )
}
