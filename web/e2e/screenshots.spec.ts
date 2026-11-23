import { mkdirSync } from 'node:fs'
import { join } from 'node:path'

import { enT, expect, fontsReady, mock, open, signIn, test, type Translate, zhT } from './fixtures'

/**
 * Screenshots of every screen for review against the designs. Runs only when
 * ICV_SHOTS_DIR names a directory: ICV_SHOTS_DIR=/some/dir npm run test:e2e.
 */
const dir = process.env.ICV_SHOTS_DIR
test.skip(!dir, 'set ICV_SHOTS_DIR to take screenshots')

type Step = (page: import('@playwright/test').Page) => Promise<void>

function screensIn(
  tr: Translate,
): [string, string, 'signed-out' | 'first-run' | 'user' | 'admin' | 'super-admin', Step?][] {
  return [
    ['login', '/login', 'signed-out'],
    [
      'login-error',
      '/login',
      'signed-out',
      async (page) => {
        await signIn(page, 'meiling', 'wrong password', tr)
        await expect(page.getByRole('alert')).toBeVisible()
      },
    ],
    [
      'totp',
      '/login',
      'signed-out',
      async (page) => {
        await signIn(page, 'meiling', undefined, tr)
        await expect(page.getByRole('heading', { name: tr('Two-step verification') })).toBeVisible()
      },
    ],
    [
      'required-password',
      '/login',
      'signed-out',
      async (page) => {
        await signIn(page, 'qiang', undefined, tr)
        await expect(page.getByRole('heading', { name: tr('Choose a new password') })).toBeVisible()
      },
    ],
    ['setup-code', '/setup', 'first-run'],
    [
      'setup-admin',
      '/setup',
      'first-run',
      async (page) => {
        await page.getByLabel(tr('Setup code')).fill(mock.setupCode)
        await page.getByRole('button', { name: tr('Continue') }).click()
        await page.getByLabel(tr('User name'), { exact: true }).fill('ming')
        await page.getByLabel(tr('Display name')).fill('Ming Wang')
        await page.getByLabel(tr('Password'), { exact: true }).fill('correct horse battery')
        await page.getByLabel(tr('Enter the password again')).fill('correct horse battery')
        await page.locator('body').click({ position: { x: 5, y: 5 } })
      },
    ],
    [
      'setup-totp',
      '/setup',
      'first-run',
      async (page) => {
        await page.getByLabel(tr('Setup code')).fill(mock.setupCode)
        await page.getByRole('button', { name: tr('Continue') }).click()
        await page.getByLabel(tr('User name'), { exact: true }).fill('ming')
        await page.getByLabel(tr('Display name')).fill('Ming Wang')
        await page.getByLabel(tr('Password'), { exact: true }).fill('correct horse battery')
        await page.getByLabel(tr('Enter the password again')).fill('correct horse battery')
        await page.getByRole('button', { name: tr('Create and continue') }).click()
        await expect(
          page.getByRole('img', { name: tr('QR code for two-step verification') }),
        ).toBeVisible()
      },
    ],
    ['photos', '/', 'admin'],
    ['photos-user', '/', 'user'],
    ['albums', '/albums', 'admin'],
    ['search', '/search', 'admin'],
    ['me', '/me', 'admin'],
    ['me-super-admin', '/me', 'super-admin'],
    ['admin-overview', '/admin', 'admin'],
    ['admin-about', '/admin/about', 'admin'],
    ['trash', '/albums/trash', 'admin'],
    [
      'notifications',
      '/me',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('Notifications, {count} need attention', { count: 3 }) })
          .click()
        await expect(page.getByRole('dialog', { name: tr('Notifications') })).toBeVisible()
      },
    ],
    [
      'change-password',
      '/me',
      'user',
      async (page) => {
        await page.getByRole('button', { name: tr('Change password') }).click()
      },
    ],
    [
      'account-filter',
      '/',
      'admin',
      async (page) => {
        const phone = (page.viewportSize()?.width ?? 0) < 768
        await page
          .getByRole('button', {
            name: tr('Filter by iCloud account: {selection}', {
              selection: phone ? tr('All accounts') : tr('All iCloud accounts'),
            }),
          })
          .click()
        await expect(page.getByRole('menu')).toBeVisible()
      },
    ],
    [
      'user-menu',
      '/',
      'user',
      async (page) => {
        if ((page.viewportSize()?.width ?? 0) < 768) {
          await page.getByRole('link', { name: tr('Me') }).click()
          return
        }
        await page.getByRole('button', { name: /Hua Wang/ }).click()
        await expect(page.getByRole('menu')).toBeVisible()
      },
    ],
    ['design-system', '/design-system', 'signed-out'],
  ]
}

const sizes = [
  { name: '1440', width: 1440, height: 900 },
  { name: '390', width: 390, height: 844 },
]

/** Traditional Chinese for every screen; English for the ones with the most text. */
const languages = [
  { prefix: '', locale: 'zh-TW', tr: zhT, only: null },
  {
    prefix: 'en-',
    locale: 'en-US',
    tr: enT,
    only: [
      'login',
      'login-error',
      'totp',
      'required-password',
      'setup-code',
      'setup-admin',
      'setup-totp',
      'photos',
      'me',
      'admin-overview',
      'notifications',
      'change-password',
      'account-filter',
      'user-menu',
    ],
  },
] as const

for (const language of languages) {
  for (const size of sizes) {
    for (const scheme of ['light', 'dark'] as const) {
      test.describe(`${language.prefix}${size.name} ${scheme}`, () => {
        test.use({
          viewport: { width: size.width, height: size.height },
          colorScheme: scheme,
          locale: language.locale,
        })
        const screens = screensIn(language.tr).filter(
          ([name]) => !language.only || (language.only as readonly string[]).includes(name),
        )
        for (const [name, path, scenario, step] of screens) {
          test(name, async ({ page }) => {
            await open(page, path, scenario)
            await page.waitForLoadState('networkidle')
            if (step) await step(page)
            await fontsReady(page)
            await page.waitForTimeout(150)
            const out = join(dir ?? '', `${language.prefix}${size.name}-${scheme}`)
            mkdirSync(out, { recursive: true })
            // Full page on desktop; the phone view as the screen shows it, plus the full scroll.
            // Open panels and dialogs are captured as the screen shows them.
            const overlay = [
              'notifications',
              'change-password',
              'account-filter',
              'user-menu',
            ].includes(name)
            await page.screenshot({
              path: join(out, `${name}.png`),
              fullPage: size.width > 400 && !overlay,
            })
            if (size.width <= 400 && !overlay) {
              // A viewport as tall as the page, so the fixed tab bar sits at the bottom.
              // Very tall pages (the design-system page) exceed what Chrome can capture at once.
              const height = await page.evaluate(() => document.documentElement.scrollHeight)
              if (height > 12_000) {
                await page.screenshot({ path: join(out, `${name}-full.png`), fullPage: true })
              } else {
                await page.setViewportSize({
                  width: size.width,
                  height: Math.max(size.height, height),
                })
                await page.waitForTimeout(100)
                await page.screenshot({ path: join(out, `${name}-full.png`) })
              }
            }
          })
        }
      })
    }
  }
}
