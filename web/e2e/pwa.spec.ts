import { expect, open, scan, test, zhT } from './fixtures'

test.describe('as an installed app', () => {
  test('Chrome finds nothing that stops installing the site', async ({ page }) => {
    await open(page, '/', 'user')
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
    const cdp = await page.context().newCDPSession(page)
    const { installabilityErrors } = (await cdp.send('Page.getInstallabilityErrors')) as {
      installabilityErrors: { errorId: string }[]
    }
    // Test browsers are private windows, where nothing installs; nothing else may stop it.
    expect(
      installabilityErrors.map((e) => e.errorId).filter((id) => id !== 'in-incognito'),
    ).toEqual([])
    const manifest = (await cdp.send('Page.getAppManifest')) as { errors: unknown[] }
    expect(manifest.errors).toEqual([])
  })

  for (const [scheme, colour] of [
    ['light', '#F7F8F8'],
    ['dark', '#131617'],
  ] as const) {
    test(`the title bar takes the page's background in the ${scheme} theme`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme })
      await open(page, '/', 'user')
      await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute('content', colour)
      const background = await page.evaluate(() => getComputedStyle(document.body).backgroundColor)
      const hex = (rgb: string) =>
        `#${(rgb.match(/\d+/g) ?? [])
          .slice(0, 3)
          .map((n) => Number(n).toString(16).padStart(2, '0'))
          .join('')}`.toUpperCase()
      expect(hex(background)).toBe(colour)
    })
  }

  test('says plainly when the device goes offline, and goes on when it is back', async ({
    page,
    context,
  }) => {
    await open(page, '/', 'user')
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
    // The timeline's thumbnails have arrived: going offline fails nothing already asked for.
    await page.waitForLoadState('networkidle')
    await context.setOffline(true)
    const status = page.getByRole('status').filter({ hasText: zhT("You're offline") })
    await expect(status).toBeVisible()
    await scan(page)
    await context.setOffline(false)
    await expect(status).toBeHidden()
  })
})
