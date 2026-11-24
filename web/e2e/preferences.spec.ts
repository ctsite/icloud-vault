import { enT, expect, mock, open, test, zhT } from './fixtures'

test.describe('preferences', () => {
  test('the theme follows the system, can be switched, and stays after a reload', async ({
    page,
  }) => {
    await page.emulateMedia({ colorScheme: 'dark' })
    await open(page, '/me', 'admin')
    const html = page.locator('html')
    await expect(html).toHaveClass(/dark/)
    const appearance = page.locator('main')
    await appearance.getByRole('radio', { name: zhT('Light') }).click()
    await expect(html).not.toHaveClass(/dark/)
    expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(
      'rgb(247, 248, 248)',
    )
    await page.reload()
    await expect(html).not.toHaveClass(/dark/)
    await expect(appearance.getByRole('radio', { name: zhT('Light') })).toHaveAttribute(
      'aria-checked',
      'true',
    )
    await appearance.getByRole('radio', { name: zhT('Dark') }).click()
    await expect(html).toHaveClass(/dark/)
    expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(
      'rgb(19, 22, 23)',
    )
  })

  test('the theme is saved for the user, not just this browser', async ({ page, context }) => {
    await open(page, '/me', 'admin')
    await page
      .locator('main')
      .getByRole('radio', { name: zhT('Dark') })
      .click()
    // Forget this browser's copy; the server's preference applies again on load.
    await page.evaluate(() => window.localStorage.clear())
    await page.reload()
    await expect(page.locator('html')).toHaveClass(/dark/)
    await context.clearCookies()
  })

  test('the language switches from Me and stays', async ({ page }) => {
    await open(page, '/me', 'admin')
    await expect(page.locator('html')).toHaveAttribute('lang', 'zh-TW')
    await page.getByRole('button', { name: new RegExp(zhT('Language')) }).click()
    // The dialog's own title changes language too.
    const dialog = page.getByRole('dialog')
    await dialog.getByRole('radio', { name: 'English' }).check()
    await expect(page.locator('html')).toHaveAttribute('lang', 'en')
    await dialog.getByRole('button', { name: enT('Done') }).click()
    await expect(page.getByRole('heading', { level: 1, name: enT('Me') })).toBeVisible()
    await page.reload()
    await expect(page.getByRole('heading', { level: 1, name: enT('Me') })).toBeVisible()
    await expect(page.getByRole('link', { name: enT('Photos') })).toBeVisible()
  })

  test('the sign-in page offers the other language', async ({ page }) => {
    await open(page, '/login')
    await page.getByRole('button', { name: 'English' }).click()
    await expect(page.getByRole('heading', { name: enT('Sign in') })).toBeVisible()
    await expect(
      page.getByText(
        enT('Vault for iCloud is not affiliated with Apple. iCloud is a trademark of Apple Inc.'),
      ),
    ).toBeVisible()
    await page.getByRole('button', { name: zhT('@language') }).click()
    await expect(page.getByRole('heading', { name: zhT('Sign in') })).toBeVisible()
  })

  test('the password can be changed, with errors shown at the fields', async ({ page }) => {
    await open(page, '/me', 'user')
    await page.getByRole('button', { name: zhT('Change password') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Change password') })
    await dialog.getByLabel(zhT('Current password'), { exact: true }).fill('not it at all')
    await dialog.getByLabel(zhT('New password'), { exact: true }).fill('a new long passphrase')
    await dialog.getByLabel(zhT('Enter the new password again')).fill('a new long passphrase')
    await dialog.getByRole('button', { name: zhT('Change password') }).click()
    await expect(dialog.getByText(zhT('That password is wrong.'))).toBeVisible()
    await dialog
      .getByLabel(zhT('Current password'), { exact: true })
      .fill('correct horse battery staple')
    await dialog.getByRole('button', { name: zhT('Change password') }).click()
    await expect(dialog).toBeHidden()
    await expect(page.getByText(zhT('Password changed'), { exact: true })).toBeVisible()
  })

  test('two-step verification can be turned on and off from Me', async ({ page }) => {
    await open(page, '/me', 'user')
    const row = page.getByRole('button', {
      name: new RegExp(zhT('Two-step verification (TOTP)').replace(/[()（）]/g, '.')),
    })
    await expect(row).toContainText(zhT('Off'))
    await row.click()
    const dialog = page.getByRole('dialog')
    // Signed in a while ago: the server wants the password again first.
    await expect(dialog.getByText(zhT('Enter your password again to continue.'))).toBeVisible()
    const password = dialog.getByLabel(zhT('Password'), { exact: true })
    await password.fill('not my password')
    await dialog.getByRole('button', { name: zhT('Continue') }).click()
    await expect(password).toHaveAttribute('aria-invalid', 'true')
    await password.fill(mock.password)
    await dialog.getByRole('button', { name: zhT('Continue') }).click()
    await expect(
      dialog.getByRole('img', { name: zhT('QR code for two-step verification') }),
    ).toBeVisible()
    await dialog.getByLabel(zhT('Digit {n}', { n: 1 })).click()
    await page.keyboard.type('246810')
    await expect(dialog.getByRole('list', { name: zhT('Recovery codes') })).toBeVisible()
    await dialog.getByRole('button', { name: zhT("I've saved them") }).click()
    await expect(row).toContainText(zhT('On'))

    await row.click()
    await page
      .getByRole('dialog')
      .getByRole('button', { name: zhT('Turn off two-step verification') })
      .click()
    await page
      .getByRole('dialog')
      .getByLabel(zhT('Current password'), { exact: true })
      .fill('correct horse battery staple')
    await page
      .getByRole('dialog')
      .getByRole('button', { name: zhT('Turn off two-step verification') })
      .click()
    await expect(row).toContainText(zhT('Off'))
  })

  test('notification channels switch on and off', async ({ page }) => {
    // The server has ntfy channels only: the household's one is on to start with.
    await open(page, '/me', 'admin')
    const ntfy = page.getByRole('switch', { name: /ntfy/ })
    await expect(ntfy).toHaveAttribute('aria-checked', 'true')
    await ntfy.click()
    await expect(ntfy).toHaveAttribute('aria-checked', 'false')
    await page.reload()
    await expect(page.getByRole('switch', { name: /ntfy/ })).toHaveAttribute(
      'aria-checked',
      'false',
    )
  })
})
