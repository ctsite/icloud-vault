import type { Page } from '@playwright/test'

import { enT, expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'
import type { Translate } from './fixtures'
import {
  addAuthenticator,
  addPasskey,
  closePasskeys,
  localhostURL,
  openPasskeys,
  passkeyButton,
  signOutFromMe,
  usePasskeyInstead,
  withoutAutofill,
} from './passkeys-flows'

async function check(page: Page) {
  await expectNoHorizontalScroll(page)
  for (const colorScheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme })
    await expect
      .poll(() => page.evaluate(() => document.documentElement.classList.contains('dark')))
      .toBe(colorScheme === 'dark')
    await scan(page)
  }
  await page.emulateMedia({ colorScheme: null })
}

/** Buttons a thumb can hit: 44 px at least. */
async function expectTouchSize(page: Page, name: string) {
  const box = await page.getByRole('button', { name }).first().boundingBox()
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
}

function flows(tr: Translate) {
  test('adds a passkey in the sheet, then signs in and opens the hidden photos with it', async ({
    page,
  }) => {
    await withoutAutofill(page)
    await addAuthenticator(page, { synced: true })
    await open(page, '/settings/security', 'user')
    const sheet = await openPasskeys(page, tr)
    await check(page)
    await expectTouchSize(page, tr('Add a passkey'))
    await addPasskey(page, tr)
    await expect(sheet.getByRole('listitem')).toContainText(tr('Synced'))
    await expectTouchSize(page, tr('Rename'))
    await check(page)
    await closePasskeys(page)

    await signOutFromMe(page, tr)
    await expectTouchSize(page, tr('Sign in with a passkey'))
    await check(page)
    await passkeyButton(page, tr).click()
    await expect(page).toHaveURL(/\/settings\/security$/)

    await page.goto('/hidden')
    await expect(usePasskeyInstead(page, tr)).toBeVisible()
    await expectTouchSize(page, tr('Use a passkey instead'))
    await check(page)
    await usePasskeyInstead(page, tr).click()
    await expect(page.getByRole('heading', { name: tr('Hidden'), level: 1 })).toBeVisible()
  })
}

test.describe('passkeys on a phone', () => {
  test.use({ baseURL: localhostURL })
  flows(zhT)
})

test.describe('passkeys on a phone, in English', () => {
  test.use({ baseURL: localhostURL, locale: 'en-US' })
  flows(enT)
})

test('at an IP address, the sign-in page and Me say why passkeys are off', async ({ page }) => {
  await open(page, '/login')
  await expect(passkeyButton(page, zhT)).toBeDisabled()
  await check(page)
  await open(page, '/settings/security', 'admin', 'passkeys')
  const sheet = await openPasskeys(page, zhT)
  await expect(sheet.getByRole('button', { name: zhT('Add a passkey') })).toBeDisabled()
  await check(page)
})
