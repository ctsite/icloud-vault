import type { Locator } from '@playwright/test'

import { accountRow } from './accounts-flows'
import { enT, expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

async function expectTouchTarget(locator: Locator) {
  const box = await locator.boundingBox()
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
  expect(box?.width ?? 0).toBeGreaterThanOrEqual(44)
}

test.describe('iCloud accounts on a phone', () => {
  test('the list is a card per account, with thumb-sized actions', async ({ page }) => {
    await open(page, '/settings/accounts', 'admin')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('iCloud accounts') }),
    ).toBeVisible()
    await expect(page.getByRole('table')).toHaveCount(0)
    await expect(
      page.getByRole('list', { name: zhT('iCloud accounts') }).getByRole('listitem'),
    ).toHaveCount(5)
    await expectTouchTarget(page.getByRole('link', { name: zhT('Add iCloud account') }))
    const meiling = accountRow(page, 'meiling.chen@example.com')
    await expectTouchTarget(meiling.getByRole('link', { name: zhT('Sign in again'), exact: true }))
    await expectTouchTarget(
      meiling.getByRole('button', {
        name: zhT('More actions for {name}', { name: "Meiling's iCloud" }),
      }),
    )
    await page.getByRole('radio', { name: new RegExp(zhT('Needs attention', {}, 'filter')) }).tap()
    await expect(
      page.getByRole('list', { name: zhT('iCloud accounts') }).getByRole('listitem'),
    ).toHaveCount(2)
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('an account page: the held deletions, the sync and the history fit, with a way back', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_ming', 'super-admin', 'ming-syncing', 'held-deletions')
    await expect(page.getByRole('heading', { level: 1, name: "Ming's iCloud" })).toBeVisible()
    const keep = page.getByRole('button', { name: zhT('Keep them, not this time') })
    await expectTouchTarget(keep)
    await expectTouchTarget(page.getByRole('button', { name: zhT('Confirm, delete them too') }))
    await expect(page.getByRole('table')).toHaveCount(0)
    await expect(
      page.getByRole('list', { name: zhT('Sync history') }).locator(':scope > li'),
    ).toHaveCount(3)
    await expectNoHorizontalScroll(page)
    await scan(page)
    await page.getByRole('link', { name: zhT('iCloud accounts') }).tap()
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('iCloud accounts') }),
    ).toBeVisible()
  })

  test('dialogs open as bottom sheets', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/photos', 'super-admin')
    await page
      .getByRole('region', { name: zhT('Sync mode'), exact: true })
      .getByRole('button', { name: zhT('Change', {}, 'mode') })
      .tap()
    const sheet = page.getByRole('dialog', { name: zhT('Sync mode') })
    await expect(sheet).toBeVisible()
    const box = await sheet.boundingBox()
    expect(Math.round((box?.y ?? 0) + (box?.height ?? 0))).toBe(844)
    await sheet.getByRole('radio', { name: new RegExp(zhT('Mirror', {}, 'mode')) }).check()
    await expect(sheet.getByRole('button', { name: zhT('Turn on mirror mode') })).toBeDisabled()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('the owner reaches their account from the accounts', async ({ page }) => {
    await open(page, '/settings/accounts', 'user')
    await page.getByRole('link', { name: zhT('Manage viewers') }).tap()
    await expect(page.getByRole('heading', { level: 1, name: "Hua's iCloud" })).toBeVisible()
    await expect(page.getByRole('tab', { name: zhT('Who can see it') })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    await expect(
      page.getByRole('link', { name: zhT('iCloud accounts'), exact: true }).first(),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
  })
})

test.describe('iCloud accounts on a phone, dark and in English', () => {
  test.use({ colorScheme: 'dark', locale: 'en-US' })

  test('the list and an account fit and pass the scan', async ({ page }) => {
    await open(page, '/settings/accounts', 'super-admin')
    await expect(
      page.getByRole('heading', { level: 1, name: enT('iCloud accounts') }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
    await page.getByRole('link', { name: /Dad's iCloud/ }).tap()
    await expect(
      page.getByText(enT('Syncing stopped after repeated failures'), { exact: true }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })
})
