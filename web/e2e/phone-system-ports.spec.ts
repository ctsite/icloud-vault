import type { Page } from '@playwright/test'

import { expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

/** Network and HTTPS on a phone when the QNAP package installed the service. */

function port(page: Page, which: 'HTTP port' | 'HTTPS port') {
  return page.getByRole('textbox', { name: new RegExp(`^${zhT(which)}`) })
}

test.describe('ports through the QNAP package on a phone', () => {
  test.use({ serverMayGoAway: true })

  test('the check, the confirmation and the panel fit the screen', async ({ page }) => {
    test.setTimeout(60_000)
    await open(page, '/settings/system/network', 'super-admin', 'qpkg-taken')
    await expect(page.getByRole('heading', { name: zhT('In effect') })).toBeVisible()
    await port(page, 'HTTPS port').fill('8581')
    await expect(
      page.getByText(
        zhT(
          'The container {name} on the NAS uses port {port}; choose another port. It was {old}.',
          { name: 'homebridge', port: 8581, old: 8485 },
        ),
      ),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    // The bar that sticks to the bottom covers the form while it scrolls: look at the page with
    // the bar in its place.
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight))
    await scan(page)
    await port(page, 'HTTPS port').fill('9443')
    await expect(
      page.getByText(
        zhT(
          'The port people use on the NAS becomes {port} too, and no program uses it there; it was {old}',
          { port: 9443, old: 8485 },
        ),
      ),
    ).toBeVisible()
    await page.getByRole('button', { name: zhT('Apply') }).tap()
    const confirm = page.getByRole('dialog', {
      name: zhT('Change the HTTPS port to {port}?', { port: 9443 }),
    })
    await expect(confirm).toBeVisible()
    const apply = confirm.getByRole('button', { name: zhT('Apply') })
    expect((await apply.boundingBox())?.height ?? 0).toBeGreaterThanOrEqual(44)
    await expectNoHorizontalScroll(page)
    await scan(page)
    await apply.tap()
    const moving = page.getByRole('dialog', {
      name: zhT('Changing the HTTPS port to {port}', { port: 9443 }),
    })
    await expect(moving).toBeVisible()
    await expectNoHorizontalScroll(page)
    await expect(
      page.getByRole('status').filter({
        hasText: zhT('The HTTPS port changed to {port}', { port: 9443 }),
      }),
    ).toBeVisible({ timeout: 15_000 })
    await expectNoHorizontalScroll(page)
  })
})
