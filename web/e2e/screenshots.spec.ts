import { mkdirSync } from 'node:fs'
import { join } from 'node:path'

import { expect, fontsReady, mock, open, signIn, test, zhT } from './fixtures'

/**
 * Screenshots of every screen for review against the designs. Runs only when
 * ICV_SHOTS_DIR names a directory: ICV_SHOTS_DIR=/some/dir npm run test:e2e.
 */
const dir = process.env.ICV_SHOTS_DIR
test.skip(!dir, 'set ICV_SHOTS_DIR to take screenshots')

type Step = (page: import('@playwright/test').Page) => Promise<void>

const screens: [
  string,
  string,
  'signed-out' | 'first-run' | 'user' | 'admin' | 'super-admin',
  Step?,
][] = [
  ['login', '/login', 'signed-out'],
  [
    'login-error',
    '/login',
    'signed-out',
    async (page) => {
      await signIn(page, 'meiling', 'wrong password')
      await expect(page.getByRole('alert')).toBeVisible()
    },
  ],
  [
    'totp',
    '/login',
    'signed-out',
    async (page) => {
      await signIn(page, 'meiling')
      await expect(page.getByRole('heading', { name: zhT('Two-step verification') })).toBeVisible()
    },
  ],
  ['setup-code', '/setup', 'first-run'],
  [
    'setup-admin',
    '/setup',
    'first-run',
    async (page) => {
      await page.getByLabel(zhT('Setup code')).fill(mock.setupCode)
      await page.getByRole('button', { name: zhT('Continue') }).click()
      await page.getByLabel(zhT('User name'), { exact: true }).fill('ming')
      await page.getByLabel(zhT('Display name')).fill('Ming Wang')
      await page.getByLabel(zhT('Password'), { exact: true }).fill('correct horse battery')
      await page.getByLabel(zhT('Enter the password again')).fill('correct horse battery')
      await page.locator('body').click({ position: { x: 5, y: 5 } })
    },
  ],
  [
    'setup-totp',
    '/setup',
    'first-run',
    async (page) => {
      await page.getByLabel(zhT('Setup code')).fill(mock.setupCode)
      await page.getByRole('button', { name: zhT('Continue') }).click()
      await page.getByLabel(zhT('User name'), { exact: true }).fill('ming')
      await page.getByLabel(zhT('Display name')).fill('Ming Wang')
      await page.getByLabel(zhT('Password'), { exact: true }).fill('correct horse battery')
      await page.getByLabel(zhT('Enter the password again')).fill('correct horse battery')
      await page.getByRole('button', { name: zhT('Create and continue') }).click()
      await expect(
        page.getByRole('img', { name: zhT('QR code for two-step verification') }),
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
        .getByRole('button', { name: zhT('Notifications, {count} need attention', { count: 3 }) })
        .click()
      await expect(page.getByRole('dialog', { name: zhT('Notifications') })).toBeVisible()
    },
  ],
  [
    'change-password',
    '/me',
    'user',
    async (page) => {
      await page.getByRole('button', { name: zhT('Change password') }).click()
    },
  ],
  ['design-system', '/design-system', 'signed-out'],
]

const sizes = [
  { name: '1440', width: 1440, height: 900 },
  { name: '390', width: 390, height: 844 },
]

for (const size of sizes) {
  for (const scheme of ['light', 'dark'] as const) {
    test.describe(`${size.name} ${scheme}`, () => {
      test.use({ viewport: { width: size.width, height: size.height }, colorScheme: scheme })
      for (const [name, path, scenario, step] of screens) {
        test(name, async ({ page }) => {
          await open(page, path, scenario)
          await page.waitForLoadState('networkidle')
          if (step) await step(page)
          await fontsReady(page)
          await page.waitForTimeout(150)
          const out = join(dir ?? '', `${size.name}-${scheme}`)
          mkdirSync(out, { recursive: true })
          // Full page on desktop; the phone view as the screen shows it, plus the full scroll.
          // Open panels and dialogs are captured as the screen shows them.
          const overlay = name === 'notifications' || name === 'change-password'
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
