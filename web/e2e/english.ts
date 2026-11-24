import type { Page } from '@playwright/test'

import { enT, expect, expectNoHorizontalScroll, mock, open, scan, test } from './fixtures'

type Scenario = 'signed-out' | 'first-run' | 'user' | 'admin' | 'super-admin'

async function signInEnglish(page: Page, username: string, password = mock.password) {
  await page.getByLabel(enT('User name')).fill(username)
  await page.getByLabel(enT('Password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: enT('Sign in'), exact: true }).click()
}

async function toSetupAdmin(page: Page) {
  await page.getByLabel(enT('Setup code')).fill(mock.setupCode)
  await page.getByRole('button', { name: enT('Continue') }).click()
  await expect(
    page.getByRole('heading', { name: enT('Create the super administrator') }),
  ).toBeVisible()
}

/** Screens with what proves each is ready, in English. */
export const englishScreens: [string, string, Scenario, (page: Page) => Promise<void>][] = [
  [
    'sign-in',
    '/login',
    'signed-out',
    async (page) => {
      await expect(page.getByRole('heading', { name: enT('Sign in') })).toBeVisible()
    },
  ],
  [
    'sign-in error',
    '/login',
    'signed-out',
    async (page) => {
      await signInEnglish(page, 'hua', 'wrong password!')
      await expect(page.getByRole('alert')).toHaveText(
        enT(
          'The user name or password is not right. {remainingAttempts} more failed tries lock sign-in for {lockMinutes} minutes.',
          { remainingAttempts: 4, lockMinutes: 15 },
        ),
      )
    },
  ],
  [
    'two-step verification',
    '/login',
    'signed-out',
    async (page) => {
      await signInEnglish(page, 'meiling')
      await expect(page.getByRole('heading', { name: enT('Two-step verification') })).toBeVisible()
    },
  ],
  [
    'new password required',
    '/login',
    'signed-out',
    async (page) => {
      await signInEnglish(page, 'qiang')
      await expect(page.getByRole('heading', { name: enT('Choose a new password') })).toBeVisible()
    },
  ],
  [
    'setup code',
    '/setup',
    'first-run',
    async (page) => {
      await expect(
        page.getByRole('heading', { name: enT('Welcome to Vault for iCloud') }),
      ).toBeVisible()
    },
  ],
  [
    'setup administrator',
    '/setup',
    'first-run',
    async (page) => {
      await toSetupAdmin(page)
      await page.getByLabel(enT('Password'), { exact: true }).fill('correct horse')
      await expect(page.getByText(enT('Strength: weak'))).toBeVisible()
      await expect(page.getByText('Set up two-step verification (recommended):')).toBeVisible()
    },
  ],
  [
    'setup two-step verification',
    '/setup',
    'first-run',
    async (page) => {
      await toSetupAdmin(page)
      await page.getByLabel(enT('User name'), { exact: true }).fill('ming')
      await page.getByLabel(enT('Display name')).fill('Ming Wang')
      await page.getByLabel(enT('Password'), { exact: true }).fill('correct horse battery')
      await page.getByLabel(enT('Enter the password again')).fill('correct horse battery')
      await page.getByRole('button', { name: enT('Create and continue') }).click()
      await expect(
        page.getByRole('img', { name: enT('QR code for two-step verification') }),
      ).toBeVisible()
    },
  ],
  [
    'photos',
    '/',
    'admin',
    async (page) => {
      await expect(page.getByRole('heading', { name: enT('Photos') }).first()).toBeVisible()
    },
  ],
  [
    'me, administrator',
    '/me',
    'admin',
    async (page) => {
      await expect(page.getByRole('heading', { name: enT('Me'), level: 1 })).toBeVisible()
      await expect(page.getByText('Viewers: Ming Wang')).toBeVisible()
    },
  ],
  [
    'me, user',
    '/me',
    'user',
    async (page) => {
      await expect(page.getByRole('heading', { name: enT('Me'), level: 1 })).toBeVisible()
    },
  ],
  [
    'overview',
    '/admin',
    'admin',
    async (page) => {
      await expect(page.getByRole('heading', { name: enT('Overview') }).first()).toBeVisible()
    },
  ],
  [
    'albums',
    '/albums',
    'admin',
    async (page) => {
      await expect(page.getByRole('heading', { name: enT('Albums') }).first()).toBeVisible()
    },
  ],
  [
    'search',
    '/search',
    'user',
    async (page) => {
      await expect(page.getByRole('heading', { name: enT('Search') }).first()).toBeVisible()
    },
  ],
  [
    'account filter, open',
    '/',
    'admin',
    async (page) => {
      // Desktops filter with chips under the title; phones with a menu.
      if ((page.viewportSize()?.width ?? 0) >= 768) {
        const chip = page
          .getByRole('group', { name: enT('Filter by iCloud account') })
          .getByRole('button', { name: "Ming's iCloud", exact: true })
        await chip.click()
        await expect(chip).toHaveAttribute('aria-pressed', 'true')
        return
      }
      await page
        .getByRole('button', {
          name: enT('Filter by iCloud account: {selection}', { selection: enT('All accounts') }),
        })
        .click()
      await expect(page.getByRole('menuitemradio', { name: "Ming's iCloud" })).toBeVisible()
    },
  ],
  [
    'user menu, open',
    '/',
    'user',
    async (page) => {
      // Phones have no sidebar; the same choices are on Me.
      if ((page.viewportSize()?.width ?? 0) < 768) {
        await page.getByRole('link', { name: enT('Me'), exact: true }).click()
        await expect(page.getByRole('heading', { name: enT('Me'), level: 1 })).toBeVisible()
        return
      }
      await page.getByRole('button', { name: /Hua Wang/ }).click()
      await expect(page.getByRole('menuitemradio', { name: enT('Dark') })).toBeVisible()
    },
  ],
  [
    'design system',
    '/design-system',
    'signed-out',
    async (page) => {
      await expect(page.locator('#components')).toBeVisible()
    },
  ],
  [
    'notifications',
    '/me',
    'admin',
    async (page) => {
      await page
        .getByRole('button', { name: enT('Notifications, {count} need attention', { count: 3 }) })
        .click()
      await expect(page.getByRole('dialog', { name: enT('Notifications') })).toBeVisible()
      await expect(page.getByText("Meiling's iCloud needs sign-in").first()).toBeVisible()
    },
  ],
  [
    'change password',
    '/me',
    'user',
    async (page) => {
      await page.getByRole('button', { name: enT('Change password') }).click()
      await expect(page.getByRole('dialog', { name: enT('Change password') })).toBeVisible()
    },
  ],
]

/** The interface in English (an English browser): text, layout and the axe scan. */
export function englishSuite() {
  test.use({ locale: 'en-US' })
  for (const scheme of ['light', 'dark'] as const) {
    test.describe(`in English, ${scheme}`, () => {
      test.use({ colorScheme: scheme })
      for (const [name, path, scenario, ready] of englishScreens) {
        test(name, async ({ page }) => {
          await open(page, path, scenario)
          await ready(page)
          await expect(page.locator('html')).toHaveAttribute('lang', 'en')
          await expectNoHorizontalScroll(page)
          await scan(page)
        })
      }
    })
  }
}
