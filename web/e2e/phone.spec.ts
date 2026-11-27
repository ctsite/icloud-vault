import { avatarButton, expect, expectNoHorizontalScroll, open, test, zhT } from './fixtures'

test.describe('phone layout', () => {
  test('a floating tab bar, the avatar at the top right, and tapping a tab plays its icon', async ({
    page,
  }) => {
    await open(page, '/', 'admin')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeAttached()
    await expect(page.getByRole('complementary')).toHaveCount(0)
    const tabs = page.getByRole('navigation', { name: zhT('Tabs') })
    await expect(tabs).toBeVisible()
    // Photos, Albums and Files (the administrator owns an account, so sees files), and Search.
    await expect(tabs.getByRole('link')).toHaveCount(4)
    await expect(tabs.getByRole('link', { name: zhT('Files') })).toBeVisible()
    const albums = tabs.getByRole('link', { name: zhT('Albums') })
    await albums.tap()
    await expect(albums).toHaveClass(/is-tapped/)
    await expect(albums).toHaveAttribute('aria-current', 'page')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Albums') })).toBeVisible()
    // Removed again once the motion has played.
    await expect(albums).not.toHaveClass(/is-tapped/)
    // The avatar is at the top right.
    const box = await avatarButton(page, zhT).first().boundingBox()
    expect((box?.x ?? 0) + (box?.width ?? 0)).toBeGreaterThan(390 - 20)
    expect(box?.y ?? 99).toBeLessThan(24)
    await expectNoHorizontalScroll(page)
  })

  test('settings and administration: the avatar’s sheet, the list, a page and back', async ({
    page,
  }) => {
    await open(page, '/', 'admin')
    await avatarButton(page, zhT).first().tap()
    const sheet = page.getByRole('dialog', { name: zhT('Settings and account') })
    await expect(sheet).toBeVisible()
    await sheet.getByRole('button', { name: new RegExp(zhT('Settings and administration')) }).tap()
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Settings and administration') }),
    ).toBeVisible()
    await page.getByRole('link', { name: new RegExp(zhT('Users and access')) }).tap()
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Users and access') }),
    ).toBeVisible()
    await page.getByRole('link', { name: zhT('Settings'), exact: true }).tap()
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Settings and administration') }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
  })

  test('a user’s settings list has no administration', async ({ page }) => {
    await open(page, '/settings', 'user')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Settings') })).toBeVisible()
    await expect(page.locator('main a[href="/settings/users"]')).toHaveCount(0)
    await expect(page.locator('main a[href="/settings/overview"]')).toHaveCount(0)
  })

  test('the avatar’s sheet leads to the notification centre, a page of its own', async ({
    page,
  }) => {
    await open(page, '/', 'admin')
    await avatarButton(page, zhT).first().tap()
    const sheet = page.getByRole('dialog', { name: zhT('Settings and account') })
    const box = await sheet.boundingBox()
    expect(Math.round((box?.y ?? 0) + (box?.height ?? 0))).toBe(844)
    await sheet.getByRole('button', { name: new RegExp(zhT('Notifications')) }).tap()
    await expect(page).toHaveURL(/\/notifications$/)
    await expect(
      page.getByText(zhT('{account} needs sign-in', { account: "Meiling's iCloud" })).first(),
    ).toBeVisible()
  })

  test('touch targets in the tab bar and the top are at least 44 px', async ({ page }) => {
    await open(page, '/', 'admin')
    const targets = [
      ...(await page
        .getByRole('navigation', { name: zhT('Tabs') })
        .getByRole('link')
        .all()),
      page.getByRole('link', { name: zhT('Search'), exact: true }),
      avatarButton(page, zhT).first(),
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
