import type { Locator, Page } from '@playwright/test'

import { enT, expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

async function expectTouchTargets(buttons: Locator[]) {
  for (const button of buttons) {
    const box = await button.boundingBox()
    expect(box?.height ?? 0, (await button.textContent()) ?? '').toBeGreaterThanOrEqual(44)
  }
}

/** The bottom of the screen: the settings space has no tab bar. */
function screenBottom(page: Page): number {
  return page.viewportSize()?.height ?? 844
}

test.describe('system settings on a phone', () => {
  test('a list of sections, then one section on its own page', async ({ page }) => {
    await open(page, '/settings/system', 'admin')
    await expect(
      page.getByRole('heading', { name: zhT('System', {}, 'settings'), level: 1 }),
    ).toBeVisible()
    const sections = page.getByRole('navigation', { name: zhT('Sections of system settings') })
    await expect(sections.getByRole('link')).toHaveCount(5)
    await expect(
      sections.getByRole('link', { name: new RegExp(zhT('Needs attention')) }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
    await sections.getByRole('link', { name: new RegExp(zhT('Network and HTTPS')) }).tap()
    await expect(
      page.getByRole('heading', { name: zhT('Network and HTTPS'), level: 1 }),
    ).toBeVisible()
    await expect(page.getByRole('link', { name: zhT('System', {}, 'settings') })).toHaveAttribute(
      'href',
      '/settings/system',
    )
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('the apply bar stays in view at the bottom while there are changes', async ({ page }) => {
    await open(page, '/settings/system/network', 'admin')
    await page.getByRole('textbox', { name: new RegExp(`^${zhT('HTTPS port')}`) }).fill('9443')
    const apply = page.getByRole('button', { name: zhT('Apply') })
    await expect(apply).toBeInViewport()
    const box = await apply.boundingBox()
    expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(screenBottom(page))
    await expectTouchTargets([
      apply,
      page.getByRole('button', { name: zhT('Discard changes') }),
      page.getByRole('button', { name: zhT('Verify') }),
      page.getByRole('button', { name: zhT('Choose file for the certificate') }),
    ])
    await apply.tap()
    await expect(
      page.getByRole('status').filter({ hasText: zhT('Applied; the service did not restart') }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
  })

  test('dialogs are bottom sheets: the file chooser and adding a channel', async ({ page }) => {
    await open(page, '/settings/system/network', 'admin')
    await page.getByRole('button', { name: zhT('Choose file for the certificate') }).tap()
    const sheet = page.getByRole('dialog', { name: zhT('Choose the certificate file') })
    await expect(sheet).toBeVisible()
    const box = await sheet.boundingBox()
    expect(Math.round((box?.y ?? 0) + (box?.height ?? 0))).toBe(844)
    await scan(page)
    await sheet.getByRole('button', { name: zhT('Cancel') }).tap()
    await open(page, '/settings/system/notifications', 'admin')
    await page.getByRole('button', { name: zhT('Add a channel') }).tap()
    await expect(page.getByRole('dialog', { name: zhT('Add a channel') })).toBeVisible()
    await scan(page)
  })

  for (const section of ['security', 'storage', 'notifications', 'general']) {
    test(`${section} fits the screen, light and dark`, async ({ page }) => {
      for (const scheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme: scheme })
        await open(page, `/settings/system/${section}`, 'admin')
        await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
        await page.waitForLoadState('networkidle')
        await expectNoHorizontalScroll(page)
        await scan(page)
      }
    })
  }
})

test.describe('system settings on a phone, in English', () => {
  test.use({ locale: 'en-US' })

  test('every section fits the screen', async ({ page }) => {
    for (const section of ['network', 'security', 'storage', 'notifications', 'general']) {
      await open(page, `/settings/system/${section}`, 'admin')
      await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
      await expect(page.locator('html')).toHaveAttribute('lang', 'en')
      await page.waitForLoadState('networkidle')
      await expectNoHorizontalScroll(page)
      await scan(page)
    }
    await open(page, '/settings/system/network', 'admin', 'port-9443-in-use')
    await page.getByRole('textbox', { name: new RegExp(`^${enT('HTTPS port')}`) }).fill('9443')
    await page.getByRole('button', { name: enT('Apply') }).tap()
    await expect(page.getByRole('alert')).toBeVisible()
    await expectNoHorizontalScroll(page)
  })
})
