import { expect, expectNoHorizontalScroll, open, test, zhT } from './fixtures'

test.describe('phone layout', () => {
  test('the tab bar replaces the sidebar, and tapping a tab plays its icon', async ({ page }) => {
    await open(page, '/', 'admin')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
    await expect(page.getByRole('complementary')).toHaveCount(0)
    const tabs = page.getByRole('navigation', { name: zhT('Tabs') })
    await expect(tabs).toBeVisible()
    const me = tabs.getByRole('link', { name: zhT('Me, {count} notifications', { count: 3 }) })
    await me.tap()
    await expect(me).toHaveClass(/is-tapped/)
    await expect(me).toHaveAttribute('aria-current', 'page')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Me') })).toBeVisible()
    // Removed again once the motion has played.
    await expect(me).not.toHaveClass(/is-tapped/)
    await expectNoHorizontalScroll(page)
  })

  test('administration is reached from Me, with a way back', async ({ page }) => {
    await open(page, '/me', 'admin')
    await page
      .getByRole('link', { name: new RegExp(zhT('Administration')) })
      .first()
      .tap()
    await expect(page.getByRole('heading', { level: 1, name: zhT('Overview') })).toBeVisible()
    const pages = page.getByRole('navigation', { name: zhT('Administration pages') })
    await pages.getByRole('link', { name: new RegExp(zhT('Users and access')) }).tap()
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Users and access') }),
    ).toBeVisible()
    await page.getByRole('link', { name: zhT('Administration') }).tap()
    await expect(page.getByRole('heading', { level: 1, name: zhT('Overview') })).toBeVisible()
    await expectNoHorizontalScroll(page)
  })

  test('a user gets no administration entry on Me', async ({ page }) => {
    await open(page, '/me', 'user')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Me') })).toBeVisible()
    await expect(page.locator('main a[href="/admin"]')).toHaveCount(0)
  })

  test('the bell on Me opens the notification centre as a bottom sheet', async ({ page }) => {
    await open(page, '/me', 'admin')
    await page
      .getByRole('button', { name: zhT('Notifications, {count} need attention', { count: 3 }) })
      .tap()
    const sheet = page.getByRole('dialog', { name: zhT('Notifications') })
    await expect(sheet).toBeVisible()
    const box = await sheet.boundingBox()
    expect(box?.y ?? 0).toBeGreaterThan(40)
    expect(Math.round((box?.y ?? 0) + (box?.height ?? 0))).toBe(844)
  })

  test('touch targets in the tab bar and headers are at least 44 px', async ({ page }) => {
    await open(page, '/me', 'admin')
    const targets = [
      ...(await page
        .getByRole('navigation', { name: zhT('Tabs') })
        .getByRole('link')
        .all()),
      page.getByRole('button', {
        name: zhT('Notifications, {count} need attention', { count: 3 }),
      }),
    ]
    for (const target of targets) {
      const box = await target.boundingBox()
      expect(box?.width ?? 0).toBeGreaterThanOrEqual(44)
      expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
    }
  })

  test('inputs are 16 px on phones, so iOS does not zoom', async ({ page }) => {
    await open(page, '/login')
    const size = await page
      .getByLabel(zhT('User name'))
      .evaluate((el) => getComputedStyle(el).fontSize)
    expect(size).toBe('16px')
  })
})
