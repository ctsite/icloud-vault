import { test as base, expect, type Page } from '@playwright/test'

import en from '../src/i18n/locales/en.json' with { type: 'json' }
import zh from '../src/i18n/locales/zh-TW.json' with { type: 'json' }

/**
 * Every test fails on a console error or warning, an uncaught exception, or
 * a Content-Security-Policy violation.
 */
export const test = base.extend<{ problems: string[] }>({
  problems: [
    async ({ page }, use) => {
      const problems: string[] = []
      page.on('console', (message) => {
        if (message.type() !== 'error' && message.type() !== 'warning') return
        // The browser logs every 4xx answer; the tests cause those on purpose
        // (wrong password, invalid fields). Anything else fails the test.
        if (
          /^Failed to load resource: the server responded with a status of 4\d\d/.test(
            message.text(),
          )
        ) {
          return
        }
        problems.push(`console.${message.type()}: ${message.text()}`)
      })
      page.on('pageerror', (error) => problems.push(`pageerror: ${error.message}`))
      await page.addInitScript(() => {
        document.addEventListener('securitypolicyviolation', (event) => {
          console.error(`CSP violation: ${event.violatedDirective} ${event.blockedURI}`)
        })
      })
      await use(problems)
      expect(problems, 'console errors, warnings or policy violations').toEqual([])
    },
    { auto: true },
  ],
})

export { expect }

type Scenario = 'signed-out' | 'first-run' | 'user' | 'admin' | 'super-admin'

/** Opens a path with the mock API reset to a scenario. */
export async function open(page: Page, path: string, scenario: Scenario = 'signed-out') {
  const separator = path.includes('?') ? '&' : '?'
  await page.goto(`${path}${separator}mock=${scenario}`)
}

/** Waits until the web fonts the page uses have loaded. */
export async function fontsReady(page: Page): Promise<void> {
  await page.evaluate(() => document.fonts.ready.then(() => undefined))
}

interface Tree {
  [key: string]: Tree | string
}

function lookup(tree: Tree, key: string, vars: Record<string, string | number>): string {
  let node: Tree | string | undefined = tree
  for (const part of key.split('.')) node = typeof node === 'object' ? node[part] : undefined
  if (typeof node !== 'string') throw new Error(`no translation for ${key}`)
  return node.replace(/\{\{\s*(\w+)\s*\}\}/g, (_, name: string) => String(vars[name] ?? ''))
}

/** Text in Traditional Chinese, from the same files the app uses. */
export function zhT(key: string, vars: Record<string, string | number> = {}): string {
  return lookup(zh, key, vars)
}

/** Text in English. */
export function enT(key: string, vars: Record<string, string | number> = {}): string {
  return lookup(en, key, vars)
}

export const mock = {
  password: 'correct horse battery staple',
  totp: '246810',
  setupCode: 'K7QP-4XWM-9TDA',
}

/** Signs in from the sign-in page (Traditional Chinese). */
export async function signIn(page: Page, username: string, password = mock.password) {
  await page.getByLabel(zhT('auth.signIn.username')).fill(username)
  await page.getByLabel(zhT('auth.signIn.password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: zhT('auth.signIn.submit') }).click()
}

/** Fails if the page scrolls sideways. */
export async function expectNoHorizontalScroll(page: Page) {
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  )
  expect(overflow, 'horizontal overflow in px').toBeLessThanOrEqual(0)
}
