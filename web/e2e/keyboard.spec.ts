import { expect, open, test, zhT } from './fixtures'

test.describe('keyboard', () => {
  test('skip link, sidebar, focus after navigation and the icon motion on focus', async ({
    page,
  }) => {
    await open(page, '/', 'admin')
    await expect(page.getByRole('heading', { level: 1, name: zhT('nav.photos') })).toBeVisible()
    await page.keyboard.press('Tab')
    const skip = page.getByRole('link', { name: zhT('app.skipToContent') })
    await expect(skip).toBeFocused()
    await expect(skip).toBeVisible()

    // Through the mark to the navigation.
    await page.keyboard.press('Tab')
    await page.keyboard.press('Tab')
    await page.keyboard.press('Tab')
    const albums = page.getByRole('complementary').getByRole('link', { name: zhT('nav.albums') })
    await expect(albums).toBeFocused()
    // The icon plays its motion on keyboard focus.
    const animation = await albums
      .locator('.ap')
      .first()
      .evaluate((el) => getComputedStyle(el).animationName)
    expect(animation).toBe('ni-lift')

    await page.keyboard.press('Enter')
    const heading = page.getByRole('heading', { level: 1, name: zhT('nav.albums') })
    await expect(heading).toBeFocused()
    await expect(
      page.getByRole('complementary').getByRole('link', { name: zhT('nav.albums') }),
    ).toHaveAttribute('aria-current', 'page')
    // The current item rests in its active look and does not play.
    expect(
      await albums
        .locator('.ap')
        .first()
        .evaluate((el) => getComputedStyle(el).animationName),
    ).toBe('none')
  })

  test('the skip link moves focus to the main region', async ({ page }) => {
    await open(page, '/me', 'user')
    await expect(page.getByRole('heading', { level: 1, name: zhT('me.title') })).toBeVisible()
    await page.keyboard.press('Tab')
    await page.keyboard.press('Enter')
    await expect(page.locator('#main')).toBeFocused()
  })

  test('the notification centre opens and closes from the keyboard, returning focus', async ({
    page,
  }) => {
    await open(page, '/', 'admin')
    const bell = page.getByRole('button', { name: zhT('shell.bellWithCount_other', { count: 3 }) })
    await bell.focus()
    await page.keyboard.press('Enter')
    const panel = page.getByRole('dialog', { name: zhT('notifications.title') })
    await expect(panel).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(panel).toBeHidden()
    await expect(bell).toBeFocused()
  })

  test('the user menu changes the theme from the keyboard', async ({ page }) => {
    await open(page, '/', 'user')
    await page.getByRole('button', { name: /Hua Wang/ }).focus()
    await page.keyboard.press('Enter')
    const dark = page.getByRole('menuitemradio', { name: zhT('me.preferences.dark') })
    await expect(dark).toBeVisible()
    await dark.focus()
    await page.keyboard.press('Enter')
    await expect(page.locator('html')).toHaveClass(/dark/)
  })

  test('reduced motion stops the icon motion', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await open(page, '/', 'admin')
    const albums = page.getByRole('complementary').getByRole('link', { name: zhT('nav.albums') })
    await albums.hover()
    expect(
      await albums
        .locator('.ap')
        .first()
        .evaluate((el) => getComputedStyle(el).animationName),
    ).toBe('none')
  })

  test('hover plays the icon once on pointer devices', async ({ page }) => {
    await open(page, '/', 'admin')
    const system = page
      .getByRole('complementary')
      .getByRole('link', { name: new RegExp(zhT('nav.system')) })
    await system.hover()
    const timing = await system
      .locator('.ap')
      .first()
      .evaluate((el) => {
        const style = getComputedStyle(el)
        return [
          style.animationName,
          style.animationDuration,
          style.animationIterationCount,
          style.animationTimingFunction,
        ]
      })
    expect(timing).toEqual(['ni-gear', '0.42s', '1', 'cubic-bezier(0.4, 0, 0.2, 1)'])
    const bell = page
      .locator('.ni-host')
      .filter({ has: page.locator('.k-bell') })
      .first()
    await bell.hover()
    expect(
      await bell.locator('.k-bell').evaluate((el) => getComputedStyle(el).animationDuration),
    ).toBe('0.52s')
  })
})
