import { useSyncExternalStore } from 'react'

/**
 * "Reduce transparency": the glass of bars, menus and sheets becomes solid.
 * It belongs to this browser, not to the person (it is about the device:
 * someone may want glass on a desktop and solid surfaces on an older
 * phone), so it is kept in localStorage and never sent to the server.
 * /theme-init.js sets `no-glass` on <html> before the first paint; this
 * module keeps it applied afterwards. The system's own setting
 * (prefers-reduced-transparency) works through CSS whatever is chosen here.
 */
export type TransparencyPreference = 'system' | 'reduce'

const storageKey = 'icloud-vault.transparency'
const listeners = new Set<() => void>()

function readStored(): TransparencyPreference {
  try {
    return window.localStorage.getItem(storageKey) === 'reduce' ? 'reduce' : 'system'
  } catch {
    return 'system'
  }
}

let preference: TransparencyPreference = typeof window === 'undefined' ? 'system' : readStored()

function apply() {
  document.documentElement.classList.toggle('no-glass', preference === 'reduce')
}

export function setTransparencyPreference(next: TransparencyPreference): void {
  preference = next
  try {
    if (next === 'reduce') window.localStorage.setItem(storageKey, 'reduce')
    else window.localStorage.removeItem(storageKey)
  } catch {
    // The choice then lasts for this page only.
  }
  apply()
  for (const listener of listeners) listener()
}

export function getTransparencyPreference(): TransparencyPreference {
  return preference
}

export function useTransparencyPreference(): TransparencyPreference {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    () => preference,
    () => 'system' as const,
  )
}
