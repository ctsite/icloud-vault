import type { Page } from '@playwright/test'

import { expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

// iCloud's shared albums on a phone: the list's section, an album's page with its
// controls at the top right, the info sheet of an item, and search's choice of part.

const grandma = '/albums/shared-albums/sa_ming_grandma'
const tiles = (page: Page) => page.locator('main a[href^="/photo/"]')

test.describe('shared albums on a phone', () => {
  test('the list has the section, two covers a row', async ({ page }) => {
    await open(page, '/albums', 'super-admin')
    const section = page.getByRole('region', { name: zhT('Shared albums'), exact: true })
    const cards = section.getByRole('link')
    await expect(cards).toHaveCount(6)
    const [first, second] = [await cards.nth(0).boundingBox(), await cards.nth(1).boundingBox()]
    expect(first && second && Math.abs(first.y - second.y)).toBeLessThan(2)
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('an album: back, who added, more and select at the top; its notes short', async ({
    page,
  }) => {
    await open(page, '/albums/shared-albums/sa_ming_reunion', 'super-admin')
    await expect(tiles(page).first()).toBeVisible()
    await expect(page.getByRole('link', { name: zhT('Albums') }).first()).toBeVisible()
    await expect(
      page.getByRole('button', { name: zhT('Download the album and more') }),
    ).toBeVisible()
    await expect(page.getByRole('button', { name: zhT('Select') })).toBeVisible()
    await expect(
      page.getByText(
        zhT(
          'Not shared now: this album is no longer among the shared albums of this account. The {n} items already backed up stay in the vault; if it is shared again, this mark goes away.',
          { n: 312 },
        ),
      ),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
    // The menu: download, and removing with what it does (or why it may not).
    await page.getByRole('button', { name: zhT('Download the album and more') }).click()
    await expect(
      page.getByRole('menuitem', { name: new RegExp(zhT('Remove the album from the vault')) }),
    ).toBeVisible()
    await page.keyboard.press('Escape')
  })

  test('the filter of who added is a button with a menu', async ({ page }) => {
    await open(page, grandma, 'super-admin')
    await expect(tiles(page).first()).toBeVisible()
    await page
      .getByRole('button', {
        name: zhT('Added by: {who}', { who: zhT('Everyone', {}, 'adders') }),
      })
      .click()
    await page.getByRole('menuitemradio', { name: 'Zhihao Lin' }).click()
    const groups = page.getByRole('main').getByRole('heading', { level: 2 })
    for (const text of await groups.allTextContents()) expect(text).toContain('Zhihao Lin')
  })

  test('an item’s info sheet tells its album and offers its one file', async ({ page }) => {
    await open(page, grandma, 'super-admin')
    await tiles(page).first().click()
    await page.getByRole('button', { name: zhT('Info') }).click()
    const sheet = page.getByRole('region', { name: zhT('A photo in a shared album') })
    await expect(sheet).toBeVisible()
    await expect(sheet.getByText(zhT('Reduced copy'))).toBeVisible()
    await expect(
      sheet.getByRole('button', { name: zhT('Download {type}', { type: 'JPEG' }) }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('search chooses its part from a menu', async ({ page }) => {
    await open(page, '/search?q=birthday', 'super-admin')
    const scope = page.getByRole('button', {
      name: new RegExp(`^${zhT('What to search: {scope}', { scope: '' })}`),
    })
    await scope.click()
    const menu = page.getByRole('menu')
    await expect(menu.getByRole('menuitemradio')).toHaveCount(4)
    await expect(menu.getByText(zhT('Photos not in the library'))).toBeVisible()
    await menu.getByRole('menuitemradio', { name: new RegExp(`^${zhT('Shared albums')}`) }).click()
    await expect(page).toHaveURL(/scope=shared/)
    await expect(
      page.getByRole('region', { name: zhT('Photos in shared albums'), exact: true }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })
})

test.describe('shared albums on a phone, dark', () => {
  test.use({ colorScheme: 'dark' })

  test('the list, an album and the info sheet pass the checks', async ({ page }) => {
    await open(page, '/albums', 'super-admin')
    await expect(
      page
        .getByRole('region', { name: zhT('Shared albums'), exact: true })
        .getByRole('link')
        .first(),
    ).toBeVisible()
    await scan(page)
    await open(page, grandma, 'super-admin')
    await tiles(page).first().click()
    await page.getByRole('button', { name: zhT('Info') }).click()
    await expect(page.getByRole('region', { name: zhT('A photo in a shared album') })).toBeVisible()
    await scan(page)
  })
})
