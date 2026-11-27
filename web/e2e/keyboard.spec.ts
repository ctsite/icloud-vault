import { avatarButton, expect, open, test, zhT } from './fixtures'

test.describe('keyboard', () => {
  test('skip link, the top bar, focus after navigation and the icon motion on focus', async ({
    page,
  }) => {
    await open(page, '/', 'admin')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeAttached()
    await page.keyboard.press('Tab')
    const skip = page.getByRole('link', { name: zhT('Skip to main content') })
    await expect(skip).toBeFocused()
    await expect(skip).toBeVisible()

    // Through the mark and Photos to Albums.
    await page.keyboard.press('Tab')
    await page.keyboard.press('Tab')
    await page.keyboard.press('Tab')
    const nav = page.getByRole('navigation', { name: zhT('Main') })
    const albums = nav.getByRole('link', { name: zhT('Albums') })
    await expect(albums).toBeFocused()
    // The icon plays its motion on keyboard focus.
    const animation = await albums
      .locator('.ap')
      .first()
      .evaluate((el) => getComputedStyle(el).animationName)
    expect(animation).toBe('ni-lift')

    await page.keyboard.press('Enter')
    const heading = page.getByRole('heading', { level: 1, name: zhT('Albums') })
    await expect(heading).toBeFocused()
    await expect(nav.getByRole('link', { name: zhT('Albums') })).toHaveAttribute(
      'aria-current',
      'page',
    )
    // The current item rests in its active look and does not play.
    expect(
      await albums
        .locator('.ap')
        .first()
        .evaluate((el) => getComputedStyle(el).animationName),
    ).toBe('none')
  })

  test('the skip link moves focus to the main region', async ({ page }) => {
    await open(page, '/settings/security', 'user')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Sign-in and security') }),
    ).toBeVisible()
    await page.keyboard.press('Tab')
    await page.keyboard.press('Enter')
    await expect(page.locator('#main')).toBeFocused()
  })

  test('the notification centre opens and closes from the keyboard, returning focus', async ({
    page,
  }) => {
    await open(page, '/', 'admin')
    const bell = page.getByRole('button', {
      name: zhT('Notifications, {count} need attention', { count: 3 }),
    })
    await bell.focus()
    await page.keyboard.press('Enter')
    const panel = page.getByRole('dialog', { name: zhT('Notifications') })
    await expect(panel).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(panel).toBeHidden()
    await expect(bell).toBeFocused()
  })

  test('the avatar menu changes the theme from the keyboard, and gives focus back', async ({
    page,
  }) => {
    await open(page, '/', 'user')
    const avatar = avatarButton(page, zhT).first()
    await avatar.focus()
    await page.keyboard.press('Enter')
    const dark = page.getByRole('radio', { name: zhT('Dark'), exact: true })
    await expect(dark).toBeVisible()
    await dark.focus()
    await page.keyboard.press('Space')
    await expect(page.locator('html')).toHaveClass(/dark/)
    await page.keyboard.press('Escape')
    await expect(avatar).toBeFocused()
  })

  test('/ puts the cursor in the search field', async ({ page }) => {
    await open(page, '/', 'user')
    const field = page.getByRole('searchbox', { name: zhT('Search') })
    await expect(field).toBeVisible()
    await expect(page.getByRole('region', { name: zhT('Photos') })).toBeVisible()
    await page.keyboard.press('/')
    await expect(field).toBeFocused()
    await expect(field).toHaveValue('')
  })

  test('reduced motion stops the icon motion', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await open(page, '/', 'admin')
    const albums = page
      .getByRole('navigation', { name: zhT('Main') })
      .getByRole('link', { name: zhT('Albums') })
    await albums.hover()
    expect(
      await albums
        .locator('.ap')
        .first()
        .evaluate((el) => getComputedStyle(el).animationName),
    ).toBe('none')
  })

  test('hover plays the icon once on pointer devices', async ({ page }) => {
    await open(page, '/settings/accounts', 'admin')
    const system = page
      .getByRole('navigation', { name: zhT('Settings and administration') })
      .getByRole('link', { name: new RegExp(`^${zhT('System', {}, 'settings')}`) })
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
