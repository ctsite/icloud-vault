import type { Locator, Page } from '@playwright/test'

import { expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

// Backup health on a phone: the account's card with its tiles two by two, the
// list as a sheet, the vault page's rows in three lines, and freeing iCloud
// storage's row right under the account menu.

const ming = '/settings/accounts/a_ming'

function card(page: Page) {
  return page.getByRole('region', { name: zhT('Backup health'), exact: true })
}

async function box(locator: Locator) {
  const found = await locator.boundingBox()
  if (!found) throw new Error('not laid out')
  return found
}

test.describe('backup health on a phone', () => {
  test('the card: tiles two by two, the list a full-width press away', async ({ page }) => {
    await open(page, ming, 'super-admin', 'health-lost')
    const health = card(page)
    const view = health.getByRole('button', { name: zhT('View these {n} files', { n: 3 }) })
    await view.scrollIntoViewIfNeeded()
    const [button, panel] = [await box(view), await box(health)]
    expect(button.height).toBeGreaterThanOrEqual(44)
    expect(button.width).toBeGreaterThan(panel.width - 60)
    const terms = health.getByRole('term')
    const [first, second, third] = [
      await box(terms.nth(0)),
      await box(terms.nth(1)),
      await box(terms.nth(2)),
    ]
    expect(Math.abs(first.y - second.y)).toBeLessThan(2)
    expect(third.y).toBeGreaterThan(first.y + 20)
    await expectNoHorizontalScroll(page)
    await scan(page)

    await view.click()
    const sheet = page.getByRole('dialog', {
      name: zhT('Files that can no longer be retrieved from iCloud'),
    })
    await expect(sheet).toBeVisible()
    const recheck = sheet.getByRole('button', { name: zhT('Verify again') })
    await expect(recheck).toBeVisible()
    expect((await box(recheck)).height).toBeGreaterThanOrEqual(44)
    for (const name of [zhT('Close'), zhT('Copy paths')]) {
      expect((await box(sheet.getByRole('button', { name }).last())).height).toBeGreaterThanOrEqual(
        44,
      )
    }
    await scan(page)
  })

  test('the vault page: each account in three lines, a link to its overview', async ({ page }) => {
    await open(page, '/settings/vault', 'super-admin', 'health-lost')
    const rows = card(page).getByRole('link')
    await expect(rows).toHaveCount(5)
    for (const index of [0, 4]) {
      const row = rows.nth(index)
      await row.scrollIntoViewIfNeeded()
      expect((await box(row)).height).toBeGreaterThanOrEqual(64)
    }
    await expect(rows.nth(4)).toContainText('2025')
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('freeing iCloud storage: one row under the account menu, the whole of it a link', async ({
    page,
  }) => {
    await open(page, '/free-space', 'super-admin', 'health-lost')
    const row = page.getByRole('link', {
      name: new RegExp(
        zhT('Backup health: {n} files can no longer be retrieved from iCloud', { n: 3 }),
      ),
    })
    await expect(row).toBeVisible()
    await expect(row).toContainText(zhT('Account overview'))
    const menu = page.getByRole('combobox').first()
    const [under, link] = [await box(menu), await box(row)]
    expect(Math.round(link.y - (under.y + under.height))).toBe(8)
    expect(link.height).toBeGreaterThanOrEqual(56)
    await expect(
      page.getByRole('button', { name: zhT('Next: see what will happen') }),
    ).toBeEnabled()
    await expectNoHorizontalScroll(page)
    await scan(page)
    await row.click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_ming$/)
  })
})
