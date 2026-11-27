import { enT, expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

test.describe('about and updates on a phone', () => {
  test('the upgrade sits at the bottom, within reach', async ({ page }) => {
    await open(page, '/settings/about', 'admin')
    await expect(
      page.getByRole('heading', { name: zhT('About and updates'), level: 1 }),
    ).toBeVisible()
    const versions = page.getByRole('region', { name: zhT('Version') }).first()
    await expect(versions).toContainText('1.3.2')
    await expect(versions).toContainText('1.4.0')
    const upgrade = page.getByRole('button', {
      name: zhT('Upgrade to {version}', { version: '1.4.0' }),
    })
    await expect(upgrade).toBeInViewport()
    // The settings space has no tab bar: the bottom of the screen.
    const tabs = { y: 844 }
    for (const button of [
      upgrade,
      page.getByRole('button', { name: zhT('Skip this version') }),
      page.getByRole('button', { name: zhT('Remind me later') }),
    ]) {
      const box = await button.boundingBox()
      expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
      expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(tabs.y)
    }
    // Nothing hides behind the bar at the end of the page.
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight))
    const last = await page
      .getByText(
        zhT('Vault for iCloud is not affiliated with Apple. iCloud is a trademark of Apple Inc.'),
      )
      .boundingBox()
    const bar = await page
      .getByText(zhT("About 2 minutes, of which the website can't be reached for about 1 minute."))
      .boundingBox()
    expect((last?.y ?? 0) + (last?.height ?? 0)).toBeLessThanOrEqual(bar?.y ?? 0)
    await expectNoHorizontalScroll(page)
    await scan(page)

    await upgrade.tap()
    const sheet = page.getByRole('dialog', {
      name: zhT('Upgrade to {version}?', { version: '1.4.0' }),
    })
    await expect(sheet).toBeVisible()
    await expect(sheet).toContainText(zhT('Run by the management package on QTS'))
    await scan(page)
    await sheet
      .getByRole('button', { name: zhT('Upgrade to {version}', { version: '1.4.0' }) })
      .tap()
    await expect(page).toHaveURL(/\/upgrade$/)
    await expect(
      page.getByRole('heading', { name: zhT('Upgrading to {version}', { version: '1.4.0' }) }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('installed by hand: the commands in the page, no bar', async ({ page }) => {
    await open(page, '/settings/about', 'admin', 'install-manual')
    await expect(page.getByLabel(zhT('Upgrade commands'))).toBeVisible()
    await expect(
      page.getByRole('button', { name: zhT('Upgrade to {version}', { version: '1.4.0' }) }),
    ).toHaveCount(0)
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  for (const [name, path, tweak] of [
    ['up to date', '/settings/about', 'up-to-date'],
    ['downloading', '/upgrade', 'upgrade-downloading'],
    ['succeeded', '/upgrade', 'upgrade-succeeded'],
    ['rolled back', '/upgrade', 'upgrade-rolled-back'],
  ] as const) {
    test(`${name} fits the screen, light and dark`, async ({ page }) => {
      for (const scheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme: scheme })
        await open(page, path, 'admin', tweak)
        await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
        await expectNoHorizontalScroll(page)
        await scan(page)
      }
    })
  }
})

test.describe('about and updates on a phone, in English', () => {
  test.use({ locale: 'en-US' })

  for (const [path, tweak] of [
    ['/settings/about', 'update-skipped'],
    ['/settings/about', 'preview-channel'],
    ['/settings/about', 'install-manual'],
    ['/upgrade', 'upgrade-downloading'],
    ['/upgrade', 'upgrade-succeeded'],
    ['/upgrade', 'upgrade-rolled-back'],
  ] as const) {
    test(`${tweak} fits the screen`, async ({ page }) => {
      await open(page, path, 'admin', tweak)
      await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
      await expect(page.locator('html')).toHaveAttribute('lang', 'en')
      await expectNoHorizontalScroll(page)
      // The bottom bar is fixed, so check its buttons against the screen too.
      for (const button of await page.locator('#main button').all()) {
        if (!(await button.isVisible())) continue
        const box = await button.boundingBox()
        expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(390)
      }
      await scan(page)
    })
  }

  test('a skipped version can be reminded about again from the bottom bar', async ({ page }) => {
    await open(page, '/settings/about', 'admin', 'update-skipped')
    const again = page.getByRole('button', { name: enT('Remind me about this version') })
    const box = await again.boundingBox()
    expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
    await again.tap()
    await expect(page.getByRole('button', { name: enT('Skip this version') })).toBeVisible()
  })
})
