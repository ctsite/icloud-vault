import { avatarButton, expect, mock, open, scan, signIn, test, zhT } from './fixtures'

/** The axe scan at phone width (390 px), light and dark. */
for (const dark of [false, true]) {
  test.describe(`accessibility on a phone, ${dark ? 'dark' : 'light'}`, () => {
    test.use({ colorScheme: dark ? 'dark' : 'light' })

    const pages: [string, string, 'signed-out' | 'first-run' | 'user' | 'admin', string][] = [
      ['sign-in', '/login', 'signed-out', 'Sign in'],
      ['setup code', '/setup', 'first-run', 'Welcome to Vault for iCloud'],
      ['photos', '/', 'admin', 'Photos'],
      ['settings and administration', '/settings', 'admin', 'Settings and administration'],
      ['administration', '/settings/overview', 'admin', 'Overview'],
      ['a user’s settings', '/settings', 'user', 'Settings'],
      ['sign-in and security', '/settings/security', 'user', 'Sign-in and security'],
      ['appearance and language', '/settings/appearance', 'user', 'Appearance and language'],
    ]
    for (const [name, path, scenario, title] of pages) {
      test(name, async ({ page }) => {
        await open(page, path, scenario)
        await expect(page.getByRole('heading', { name: zhT(title) }).first()).toBeVisible()
        await scan(page)
      })
    }

    test('two-step verification', async ({ page }) => {
      await open(page, '/login')
      await signIn(page, 'meiling')
      await expect(page.getByRole('heading', { name: zhT('Two-step verification') })).toBeVisible()
      await scan(page)
    })

    test('setup administrator', async ({ page }) => {
      await open(page, '/setup', 'first-run')
      await page.getByLabel(zhT('Setup code')).fill(mock.setupCode)
      await page.getByRole('button', { name: zhT('Continue') }).click()
      await expect(
        page.getByRole('heading', { name: zhT('Create the super administrator') }),
      ).toBeVisible()
      await scan(page)
    })

    test('the avatar’s sheet and the notification centre', async ({ page }) => {
      await open(page, '/', 'admin')
      await avatarButton(page, zhT).first().tap()
      await expect(page.getByRole('dialog', { name: zhT('Settings and account') })).toBeVisible()
      await scan(page)
      await page.goto('/notifications')
      await expect(
        page.getByText(zhT('{account} needs sign-in', { account: "Meiling's iCloud" })).first(),
      ).toBeVisible()
      await scan(page)
    })

    test('the change-password sheet', async ({ page }) => {
      await open(page, '/settings/security', 'user')
      await page.getByRole('button', { name: zhT('Change password') }).tap()
      await expect(page.getByRole('dialog', { name: zhT('Change password') })).toBeVisible()
      await scan(page)
    })
  })
}
