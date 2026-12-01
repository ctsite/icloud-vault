/**
 * Which picture the page shows before the website's code runs (the boot
 * frame, boot-frame.ts): chosen from the address and from whether this
 * browser was signed in last time, so a first paint already looks like the
 * page that follows. `/theme-init.js` makes the same choice before the first
 * paint (it cannot import this module); a unit test keeps the two in step.
 *
 * - `photos`: the photo pages, signed in: the top bar, a month and rows of photos.
 * - `bar`: the files and the notifications, signed in: the top bar only.
 * - `black`: the viewer and a file's preview, signed in (they are always dark).
 * - `plain`: everything else, and any page for a browser not signed in last
 *   time: the background and a faint product mark.
 */
export type BootVariant = 'photos' | 'bar' | 'black' | 'plain'

/** Set while this browser is signed in; a boolean only, never who. */
export const signedInKey = 'icloud-vault.signed-in'

const black = /^\/(photo|file)\/[^/]+\/?$/
const photos = /^\/(photos|albums|search|hidden|trash|left-icloud)(\/|$)/
const bar = /^\/(files|notifications)(\/|$)/

export function bootVariant(path: string, signedIn: boolean): BootVariant {
  if (!signedIn) return 'plain'
  if (black.test(path)) return 'black'
  if (path === '/' || photos.test(path)) return 'photos'
  if (bar.test(path)) return 'bar'
  return 'plain'
}

/**
 * Whether the user signed in here saw Files last time ('1' or '0'; gone
 * when signed out): the first bars are drawn with it before the accounts
 * say, so in the common case nothing changes when they do.
 */
export const seesFilesKey = 'icloud-vault.sees-files'

/** Whether this browser was signed in when it last knew. */
export function wasSignedIn(): boolean {
  try {
    return window.localStorage.getItem(signedInKey) === '1'
  } catch {
    return false
  }
}

/**
 * Remembers whether the browser is signed in, for the next first paint:
 * set while signed in, gone once signed out (or when the site needs setting
 * up). Mid-sign-in (the second step) leaves it as it was.
 */
export function rememberSignedIn(state: 'authenticated' | 'anonymous' | 'setup_required'): void {
  try {
    if (state === 'authenticated') {
      window.localStorage.setItem(signedInKey, '1')
    } else {
      window.localStorage.removeItem(signedInKey)
      window.localStorage.removeItem(seesFilesKey)
    }
  } catch {
    // Without storage the next first paint is the plain one.
  }
}

/** Whether the user saw Files last time; null when not known. */
export function sawFiles(): boolean | null {
  try {
    const value = window.localStorage.getItem(seesFilesKey)
    return value === '1' ? true : value === '0' ? false : null
  } catch {
    return null
  }
}

/** Remembers whether the user sees Files, once the accounts say. */
export function rememberSeesFiles(files: boolean): void {
  try {
    window.localStorage.setItem(seesFilesKey, files ? '1' : '0')
  } catch {
    // Not remembered: the next first bars keep Files' place until the accounts say.
  }
}

/** Shows the boot frame's picture for a page (while a redirect or the first page's code loads). */
export function applyBootVariant(path: string, signedIn: boolean): void {
  document.documentElement.dataset.boot = bootVariant(path, signedIn)
}
