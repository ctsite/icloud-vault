import type { Locator } from '@playwright/test'

import {
  enT,
  expect,
  expectNoHorizontalScroll,
  open,
  scan,
  test,
  zhT,
  type Translate,
} from './fixtures'
import { fillSignIn, toSignIn } from './link-steps'

async function expectTouchTarget(locator: Locator) {
  const box = await locator.boundingBox()
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
  expect(box?.width ?? 0).toBeGreaterThanOrEqual(44)
}

const account = '/settings/accounts/a_ming'

async function folders(page: import('@playwright/test').Page, tr: Translate) {
  // A failed move: the long paths wrap, and both ways out are thumb-sized.
  await open(page, account, 'super-admin', 'move-failed')
  const failed = page
    .getByRole('alert')
    .filter({ hasText: tr("Didn't move into the account folder") })
  await expect(failed).toContainText('/icloud/ming/ming.wang@example.com')
  await expectNoHorizontalScroll(page)
  await expectTouchTarget(failed.getByRole('button', { name: tr('Try again') }))
  const choose = failed.getByRole('button', { name: tr('Choose another account folder') })
  await expectTouchTarget(choose)
  await scan(page)
  await choose.tap()
  const dialog = page.getByRole('dialog', { name: tr('Choose another account folder') })
  await expect(dialog.getByLabel(tr('Account folder'))).toBeVisible()
  await expectTouchTarget(dialog.getByRole('button', { name: tr('Move here') }))
  await expectNoHorizontalScroll(page)
  await scan(page)

  // Stuck half way: no buttons, and the command still fits.
  await open(page, account, 'super-admin', 'move-stuck')
  await expect(
    page
      .getByRole('alert')
      .filter({ hasText: tr("This account's folders stopped moving half way") }),
  ).toContainText('icloud-vault account folders list')
  await expectNoHorizontalScroll(page)

  // Done: put away with a thumb.
  await open(page, account, 'super-admin', 'move-done')
  const done = page.getByRole('region', { name: tr('Moved into the account folder') })
  await expectTouchTarget(done.getByRole('button', { name: tr('Got it') }))
  await expectNoHorizontalScroll(page)

  // The photos tab: where it backs up, and moving it elsewhere.
  await open(page, `${account}/photos`, 'super-admin')
  const where = page.getByRole('region', { name: tr('Where it backs up') })
  await expect(where).toContainText('/icloud/ming/ming.wang@example.com/shared-albums')
  await expectNoHorizontalScroll(page)
  const move = where.getByRole('button', { name: tr('Move elsewhere…') })
  await expectTouchTarget(move)
  await move.tap()
  await expect(page.getByRole('dialog', { name: tr('Move the account folder') })).toBeVisible()
  await expectNoHorizontalScroll(page)
  await scan(page)
}

async function refusals(page: import('@playwright/test').Page, tr: Translate) {
  await open(page, '/link', 'user')
  await toSignIn(page, tr)
  // Apple refuses with a code the site doesn't know: icloud.com and the code, by thumb.
  await fillSignIn(page, tr, 'odd@example.com')
  await page.getByRole('button', { name: tr('Sign in'), exact: true }).tap()
  const refused = page.getByRole('alert')
  await expect(refused).toContainText('-20999')
  await expectTouchTarget(refused.getByRole('link', { name: tr('Open icloud.com') }))
  await expectTouchTarget(
    refused.getByRole('button', { name: tr('Copy the code {code}', { code: '-20999' }) }),
  )
  await expectNoHorizontalScroll(page)
  await scan(page)
  // Twice refused: the server's own pause, with the time to try again.
  const again = page.waitForResponse(
    (r) => r.url().endsWith('/api/v1/apple/sessions') && r.request().method() === 'POST',
  )
  await fillSignIn(page, tr, 'odd@example.com')
  await page.getByRole('button', { name: tr('Sign in'), exact: true }).tap()
  expect((await again).status()).toBe(409)
  await fillSignIn(page, tr, 'odd@example.com')
  await page.getByRole('button', { name: tr('Sign in'), exact: true }).tap()
  const paused = page.getByRole('alert')
  await expect(paused).toContainText(
    tr('You can try again after {time}.', { time: '' })
      .replace(/[。.]$/, '')
      .trim(),
  )
  await expectTouchTarget(paused.getByRole('link', { name: tr('Open icloud.com') }))
  await expectNoHorizontalScroll(page)
  await scan(page)
}

test.describe('account folders on a phone', () => {
  test('the notices and the move fit, with thumb-sized actions', async ({ page }) => {
    await folders(page, zhT)
  })

  test('a sign-in Apple refuses, then the pause, fit', async ({ page }) => {
    await refusals(page, zhT)
  })
})

test.describe('account folders on a phone, in English and dark mode', () => {
  test.use({ locale: 'en-US', colorScheme: 'dark' })

  test('the notices and the move fit, with thumb-sized actions', async ({ page }) => {
    await folders(page, enT)
  })

  test('a sign-in Apple refuses, then the pause, fit', async ({ page }) => {
    await refusals(page, enT)
  })
})
