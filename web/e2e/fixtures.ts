import AxeBuilder from '@axe-core/playwright'
import { test as base, expect, type Locator, type Page } from '@playwright/test'

import zh from '../src/i18n/locales/zh-TW.json' with { type: 'json' }
import { fillPlaceholders, valueEnd, valueStart } from '../src/i18n/spacing'

/**
 * Every test fails on a console error or warning, an uncaught exception, or
 * a Content-Security-Policy violation.
 */
export const test = base.extend<{
  problems: string[]
  serverMayGoAway: boolean
  serverMayBeBusy: boolean
  /** How many times the CPU is slowed (1: not at all). */
  cpuSlowdown: number
  /** The day the pages think it is (`YYYY-MM-DD`), when not today. */
  today: string | null
}>({
  /**
   * `ICV_E2E_TODAY=2026-10-19` runs every page as if it were that day (from
   * 10:00 in Taipei, the clock then running on). The mock's library is
   * generated around today, so each day lays out other groups: this brings
   * out tests that pass only on some days. Off unless set; a test that sets
   * the clock itself still does.
   */
  today: [
    async ({ page }, use) => {
      const day = process.env.ICV_E2E_TODAY ?? null
      if (day) await page.clock.install({ time: new Date(`${day}T10:00:00+08:00`) })
      await use(day)
    },
    { auto: true },
  ],
  /**
   * `ICV_E2E_CPU_SLOWDOWN=6` runs every page with the CPU slowed that many
   * times (Chrome's throttling), to bring out tests that pass only because
   * the machine is fast. Off unless set.
   */
  cpuSlowdown: [
    async ({ page }, use) => {
      const rate = Number(process.env.ICV_E2E_CPU_SLOWDOWN ?? 1)
      if (rate > 1) {
        const cdp = await page.context().newCDPSession(page)
        await cdp.send('Emulation.setCPUThrottlingRate', { rate })
      }
      await use(rate)
    },
    { auto: true },
  ],
  /**
   * Set for tests where the mock server is unreachable on purpose (an upgrade
   * restarting it): failed API requests and the stream's reconnects are then expected.
   */
  serverMayGoAway: [false, { option: true }],
  /** Set for tests where the API answers 503 on purpose (iCloud throttling, passed on). */
  serverMayBeBusy: [false, { option: true }],
  problems: [
    async ({ page, serverMayGoAway, serverMayBeBusy }, use) => {
      const problems: string[] = []
      page.on('console', (message) => {
        if (message.type() !== 'error' && message.type() !== 'warning') return
        // The browser logs every 4xx answer of the API; the tests cause those on
        // purpose (wrong password, invalid fields). A 4xx on anything else (a
        // font, an icon, a chunk) still fails the test.
        if (
          /^Failed to load resource: the server responded with a status of 4\d\d/.test(
            message.text(),
          ) &&
          message.location().url.includes('/api/v1/')
        ) {
          return
        }
        if (
          serverMayBeBusy &&
          message
            .text()
            .startsWith('Failed to load resource: the server responded with a status of 503') &&
          message.location().url.includes('/api/v1/')
        ) {
          return
        }
        if (
          serverMayGoAway &&
          /^Failed to load resource: net::ERR_(FAILED|CONNECTION_REFUSED)|EventSource/.test(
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
      // A value mark that escaped the spacing step would show as a box.
      if (!page.isClosed() && page.url().startsWith('http')) {
        const html = await page.content().catch(() => '')
        if (html.includes(valueStart) || html.includes(valueEnd)) {
          problems.push('a value mark reached the page')
        }
      }
      expect(problems, 'console errors, warnings or policy violations').toEqual([])
    },
    { auto: true },
  ],
})

export { expect }

export type Scenario = 'signed-out' | 'first-run' | 'user' | 'admin' | 'super-admin'

/** Opens a path with the mock API reset to a scenario. */
/**
 * Opens a page with a fresh mock state: a scenario, then named tweaks
 * (src/mocks/areas/index.ts), e.g. `open(page, '/settings/accounts/a_ming', 'admin', 'held-deletions')`.
 */
export async function open(
  page: Page,
  path: string,
  scenario: Scenario = 'signed-out',
  ...tweaks: string[]
) {
  const separator = path.includes('?') ? '&' : '?'
  const extra = tweaks.map((name) => `&tweak=${encodeURIComponent(name)}`).join('')
  await page.goto(`${path}${separator}mock=${scenario}${extra}`)
}

/** Waits until the web fonts the page uses have loaded. */
export async function fontsReady(page: Page): Promise<void> {
  await page.evaluate(() => document.fonts.ready.then(() => undefined))
}

const catalog = zh as Record<string, string>

function fill(
  text: string,
  vars: Record<string, string | number>,
  language: 'zh-TW' | 'en',
): string {
  return fillPlaceholders(text, vars, language)
}

/**
 * The Traditional Chinese for an English text, from the same file the website
 * uses (with `context`, the `<text>_<context>` entry). Fails when there is none,
 * so a test never silently compares English with English.
 */
export function zhT(
  english: string,
  vars: Record<string, string | number> = {},
  context?: string,
): string {
  const key = context ? `${english}_${context}` : english
  const text = catalog[key] ?? catalog[`${key}_other`]
  if (text === undefined) throw new Error(`no Traditional Chinese for ${JSON.stringify(key)}`)
  return fill(text, vars, 'zh-TW')
}

/** The English text with its placeholders filled. */
export function enT(english: string, vars: Record<string, string | number> = {}): string {
  return fill(english, vars, 'en')
}

export const mock = {
  password: 'correct horse battery staple',
  totp: '246810',
  setupCode: 'K7QP-4XWM-9TDA',
}

/** Signs in from the sign-in page (Traditional Chinese). */
/** Looks up the text the page shows for an English text: zhT, or enT for an English page. */
export type Translate = (
  english: string,
  vars?: Record<string, string | number>,
  context?: string,
) => string

export async function signIn(
  page: Page,
  username: string,
  password = mock.password,
  tr: Translate = zhT,
) {
  await page.getByLabel(tr('User name')).fill(username)
  await page.getByLabel(tr('Password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
}

/** Fails if the page scrolls sideways. */
export async function expectNoHorizontalScroll(page: Page) {
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  )
  expect(overflow, 'horizontal overflow in px').toBeLessThanOrEqual(0)
}

/** Runs axe (WCAG 2.2 A and AA, best practices) and fails on any finding. */
export async function scan(page: Page, { modalListbox = false } = {}) {
  // Colours ease over 140 ms (hover, a state just changed): measure the settled ones.
  await page.waitForTimeout(220)
  let builder = new AxeBuilder({ page })
  if (modalListbox) {
    // An open select hides the rest of the page from assistive technology and
    // traps focus in its list, so the page behind has no reachable landmarks.
    builder = builder.disableRules([
      'aria-hidden-focus',
      'landmark-one-main',
      'page-has-heading-one',
      'region',
    ])
  }
  const results = await builder
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'])
    .analyze()
  const summary = results.violations.map(
    (v) =>
      `${v.id} (${v.impact}): ${v.nodes
        .map((n) => n.target.join(' '))
        .slice(0, 4)
        .join(' | ')}`,
  )
  expect(summary).toEqual([])
}

/** A text as a regular expression that matches it literally. */
export function literal(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

/** The avatar's button (top right): its name is "<name>: settings and account". */
export function avatarButton(page: Page, tr: Translate): Locator {
  const [head = '', tail = ''] = tr('{name}: settings and account', { name: '\u0000' }).split(
    '\u0000',
  )
  return page.getByRole('button', { name: new RegExp(`^${literal(head)}.+${literal(tail)}`) })
}

/** Opens the avatar's menu (a popover on desktops, a sheet on phones). */
export async function openAvatarMenu(page: Page, tr: Translate): Promise<void> {
  await avatarButton(page, tr).first().click()
}

/** Signs out from the avatar's menu and waits for the sign-in page. */
export async function signOutFromMenu(page: Page, tr: Translate): Promise<void> {
  await openAvatarMenu(page, tr)
  await page
    .getByRole('dialog', { name: tr('Settings and account') })
    .getByRole('button', { name: tr('Sign out'), exact: true })
    .click()
  await expect(page.getByRole('heading', { name: tr('Sign in'), exact: true })).toBeVisible()
}
