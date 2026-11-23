import { expect, mock, open, scan, signIn, test, zhT } from './fixtures'

/** The axe scan at phone width (390 px), light and dark. */
for (const dark of [false, true]) {
  test.describe(`accessibility on a phone, ${dark ? 'dark' : 'light'}`, () => {
    test.use({ colorScheme: dark ? 'dark' : 'light' })

    const pages: [string, string, 'signed-out' | 'first-run' | 'user' | 'admin', string][] = [
      ['sign-in', '/login', 'signed-out', 'auth.signIn.title'],
      ['setup code', '/setup', 'first-run', 'setup.code.title'],
      ['photos', '/', 'admin', 'nav.photos'],
      ['me', '/me', 'admin', 'me.title'],
      ['administration', '/admin', 'admin', 'nav.overview'],
      ['a user', '/me', 'user', 'me.title'],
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
      await expect(page.getByRole('heading', { name: zhT('auth.totp.title') })).toBeVisible()
      await scan(page)
    })

    test('setup administrator', async ({ page }) => {
      await open(page, '/setup', 'first-run')
      await page.getByLabel(zhT('setup.code.label')).fill(mock.setupCode)
      await page.getByRole('button', { name: zhT('setup.code.submit') }).click()
      await expect(page.getByRole('heading', { name: zhT('setup.admin.title') })).toBeVisible()
      await scan(page)
    })

    test('the notification sheet', async ({ page }) => {
      await open(page, '/me', 'admin')
      await page.getByRole('button', { name: zhT('shell.bellWithCount_other', { count: 3 }) }).tap()
      await expect(page.getByRole('dialog', { name: zhT('notifications.title') })).toBeVisible()
      await scan(page)
    })

    test('the change-password sheet', async ({ page }) => {
      await open(page, '/me', 'user')
      await page.getByRole('button', { name: zhT('me.security.password') }).tap()
      await expect(page.getByRole('dialog', { name: zhT('me.changePassword.title') })).toBeVisible()
      await scan(page)
    })
  })
}
