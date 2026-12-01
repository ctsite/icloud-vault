/// <reference types="node" />
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

import { afterEach, describe, expect, it } from 'vitest'

import {
  applyBootVariant,
  bootVariant,
  rememberSeesFiles,
  rememberSignedIn,
  sawFiles,
  seesFilesKey,
  signedInKey,
  wasSignedIn,
  type BootVariant,
} from './boot-variant'

// Tests run from web/ (the package root).
const themeInit = readFileSync(join(process.cwd(), 'public/theme-init.js'), 'utf8')

/** Runs /theme-init.js as the page does before its first paint, at `path`. */
function runThemeInit(path: string) {
  window.history.replaceState(null, '', path)
  const root = document.documentElement
  for (const name of ['data-boot', 'data-boot-size', 'data-boot-lang', 'data-boot-files']) {
    root.removeAttribute(name)
  }
  // As the browser runs it: a classic script in the page's global scope.
  window.eval(themeInit)
  return {
    variant: root.getAttribute('data-boot'),
    size: root.getAttribute('data-boot-size'),
    lang: root.getAttribute('data-boot-lang'),
    files: root.getAttribute('data-boot-files'),
  }
}

const cases: [string, boolean, BootVariant][] = [
  ['/', true, 'photos'],
  ['/', false, 'plain'],
  ['/photos', true, 'photos'],
  ['/albums', true, 'photos'],
  ['/albums/al_1', true, 'photos'],
  ['/albums/smart/videos', true, 'photos'],
  ['/albums/shared/sl_1', true, 'photos'],
  ['/search', true, 'photos'],
  ['/hidden', true, 'photos'],
  ['/trash', true, 'photos'],
  ['/left-icloud', true, 'photos'],
  ['/albums', false, 'plain'],
  ['/files', true, 'bar'],
  ['/files/folders/f_1', true, 'bar'],
  ['/files/trash', true, 'bar'],
  ['/notifications', true, 'bar'],
  ['/files', false, 'plain'],
  ['/photo/as_1', true, 'black'],
  ['/file/fi_1', true, 'black'],
  ['/photo/as_1', false, 'plain'],
  ['/login', true, 'plain'],
  ['/login/totp', true, 'plain'],
  ['/setup', true, 'plain'],
  ['/required', true, 'plain'],
  ['/settings', true, 'plain'],
  ['/settings/accounts/a_1', true, 'plain'],
  ['/link', true, 'plain'],
  ['/free-space', true, 'plain'],
  ['/upgrade', true, 'plain'],
  ['/albumsx', true, 'plain'],
  ['/photo', true, 'plain'],
  ['/nowhere', true, 'plain'],
]

afterEach(() => {
  window.history.replaceState(null, '', '/')
  document.documentElement.removeAttribute('data-boot')
})

describe('the boot frame’s picture', () => {
  it.each(cases)('%s, signed in last time: %s → %s', (path, signedIn, variant) => {
    expect(bootVariant(path, signedIn)).toBe(variant)
  })

  it.each(cases)('theme-init.js chooses the same for %s (%s)', (path, signedIn) => {
    if (signedIn) window.localStorage.setItem(signedInKey, '1')
    expect(runThemeInit(path).variant).toBe(bootVariant(path, signedIn))
  })

  it('takes only "1" as signed in', () => {
    window.localStorage.setItem(signedInKey, 'yes')
    expect(runThemeInit('/').variant).toBe('plain')
    expect(wasSignedIn()).toBe(false)
  })

  it('draws the grid at the size chosen last', () => {
    window.localStorage.setItem(signedInKey, '1')
    expect(runThemeInit('/').size).toBe('medium')
    window.localStorage.setItem('icloud-vault.grid-size', 'small')
    expect(runThemeInit('/').size).toBe('small')
    window.localStorage.setItem('icloud-vault.grid-size', 'large')
    expect(runThemeInit('/').size).toBe('large')
    window.localStorage.setItem('icloud-vault.grid-size', 'huge')
    expect(runThemeInit('/').size).toBe('medium')
  })

  it('measures the navigation for Chinese when the site will show Chinese', () => {
    expect(runThemeInit('/').lang).toBeNull()
    window.localStorage.setItem('icloud-vault.language', 'zh-TW')
    expect(runThemeInit('/').lang).toBe('zh')
    window.localStorage.setItem('icloud-vault.language', 'en')
    expect(runThemeInit('/').lang).toBeNull()
  })

  it('draws the navigation without Files when the user saw none last time', () => {
    window.localStorage.setItem(signedInKey, '1')
    expect(runThemeInit('/').files).toBeNull()
    rememberSeesFiles(true)
    expect(runThemeInit('/').files).toBeNull()
    rememberSeesFiles(false)
    expect(runThemeInit('/').files).toBe('0')
  })

  it('shows a redirect’s target as it will look', () => {
    applyBootVariant('/albums', true)
    expect(document.documentElement.dataset.boot).toBe('photos')
    applyBootVariant('/login', false)
    expect(document.documentElement.dataset.boot).toBe('plain')
  })
})

describe('the signed-in mark', () => {
  it('is set while signed in, and only says so', () => {
    expect(wasSignedIn()).toBe(false)
    rememberSignedIn('authenticated')
    expect(window.localStorage.getItem(signedInKey)).toBe('1')
    expect(wasSignedIn()).toBe(true)
  })

  it('remembers whether the user sees Files, as a yes or no only', () => {
    expect(sawFiles()).toBeNull()
    rememberSeesFiles(true)
    expect(window.localStorage.getItem(seesFilesKey)).toBe('1')
    expect(sawFiles()).toBe(true)
    rememberSeesFiles(false)
    expect(window.localStorage.getItem(seesFilesKey)).toBe('0')
    expect(sawFiles()).toBe(false)
  })

  it('forgets Files with the sign-out', () => {
    rememberSignedIn('authenticated')
    rememberSeesFiles(true)
    rememberSignedIn('anonymous')
    expect(window.localStorage.getItem(seesFilesKey)).toBeNull()
  })

  it('goes once signed out, or when the site needs setting up', () => {
    rememberSignedIn('authenticated')
    rememberSignedIn('anonymous')
    expect(window.localStorage.getItem(signedInKey)).toBeNull()
    rememberSignedIn('authenticated')
    rememberSignedIn('setup_required')
    expect(window.localStorage.getItem(signedInKey)).toBeNull()
  })
})
