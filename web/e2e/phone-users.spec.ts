import type { Page } from '@playwright/test'

import { morning, startsWith } from './admin-api'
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

async function cardsToUser(page: Page, tr: Translate) {
  await open(page, '/settings/users', 'super-admin')
  await expect(page.getByRole('heading', { level: 1, name: tr('Users and access') })).toBeVisible()
  const cards = page.getByRole('list', { name: tr('Users') })
  await expect(cards.getByRole('listitem')).toHaveCount(4)
  await expect(cards.getByRole('listitem').first()).toContainText(tr('Super administrator'))
  await expectNoHorizontalScroll(page)
  await scan(page)
  await cards.getByRole('link', { name: 'Meiling Chen' }).tap()
  await expect(page.getByRole('heading', { level: 1, name: 'Meiling Chen' })).toBeVisible()
  await expect(page.getByRole('region', { name: 'Meiling Chen' })).toBeVisible()
  await expectNoHorizontalScroll(page)
}

test.describe('users and access on a phone', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.install({ time: morning })
  })

  test('lists users as cards, each leading to the user’s page', async ({ page }) => {
    await cardsToUser(page, zhT)
    await scan(page)
    await page.getByRole('link', { name: zhT('Users and access') }).tap()
    await expect(page).toHaveURL(/\/settings\/users$/)
  })

  test('gives access and opens the actions from the user’s page', async ({ page }) => {
    await open(page, '/settings/users/u_hua', 'admin')
    const row = page
      .getByRole('region', { name: 'Hua Wang' })
      .getByRole('listitem')
      .filter({ hasText: "Dad's iCloud" })
    const add = row.getByRole('button', { name: zhT('Add as viewer') })
    const box = await add.boundingBox()
    expect(box?.height).toBeGreaterThanOrEqual(44)
    await add.tap()
    await page.getByRole('button', { name: zhT('Give access') }).tap()
    await expect(row.getByText(zhT('Viewer'), { exact: true })).toBeVisible()
    await page
      .getByRole('button', { name: zhT('More actions for {name}', { name: 'Hua Wang' }) })
      .tap()
    await expect(
      page.getByRole('menuitem', { name: startsWith(zhT('Reset password')) }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('adds a user in a bottom sheet', async ({ page }) => {
    await open(page, '/settings/users', 'admin')
    await page.getByRole('button', { name: zhT('Add user') }).tap()
    const sheet = page.getByRole('dialog', { name: zhT('Add user') })
    await expect(sheet).toBeVisible()
    await sheet.getByLabel(zhT('User name'), { exact: true }).fill('kai')
    await sheet.getByLabel(zhT('Display name')).fill('Kai Lin')
    await scan(page)
    await sheet.getByRole('button', { name: zhT('Add user') }).tap()
    await expect(
      page.getByRole('dialog', { name: zhT('{name} was added', { name: 'Kai Lin' }) }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
  })
})

test.describe('users and access on a phone, dark and in English', () => {
  test.use({ colorScheme: 'dark', locale: 'en-US' })
  test('lists users as cards and opens one', async ({ page }) => {
    await page.clock.install({ time: morning })
    await cardsToUser(page, enT)
    await scan(page)
  })
})
