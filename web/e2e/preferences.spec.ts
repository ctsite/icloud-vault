import { enT, expect, open, test, zhT } from './fixtures'

test.describe('preferences', () => {
  test('the theme follows the system, can be switched, and stays after a reload', async ({
    page,
  }) => {
    await page.emulateMedia({ colorScheme: 'dark' })
    await open(page, '/me', 'admin')
    const html = page.locator('html')
    await expect(html).toHaveClass(/dark/)
    const appearance = page.locator('main')
    await appearance.getByRole('radio', { name: zhT('me.preferences.light') }).click()
    await expect(html).not.toHaveClass(/dark/)
    expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(
      'rgb(247, 248, 248)',
    )
    await page.reload()
    await expect(html).not.toHaveClass(/dark/)
    await expect(
      appearance.getByRole('radio', { name: zhT('me.preferences.light') }),
    ).toHaveAttribute('aria-checked', 'true')
    await appearance.getByRole('radio', { name: zhT('me.preferences.dark') }).click()
    await expect(html).toHaveClass(/dark/)
    expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(
      'rgb(19, 22, 23)',
    )
  })

  test('the theme is saved for the user, not just this browser', async ({ page, context }) => {
    await open(page, '/me', 'admin')
    await page
      .locator('main')
      .getByRole('radio', { name: zhT('me.preferences.dark') })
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
    await page.getByRole('button', { name: new RegExp(zhT('me.preferences.language')) }).click()
    // The dialog's own title changes language too.
    const dialog = page.getByRole('dialog')
    await dialog.getByRole('radio', { name: 'English' }).check()
    await expect(page.locator('html')).toHaveAttribute('lang', 'en')
    await dialog.getByRole('button', { name: enT('common.done') }).click()
    await expect(page.getByRole('heading', { level: 1, name: enT('me.title') })).toBeVisible()
    await page.reload()
    await expect(page.getByRole('heading', { level: 1, name: enT('me.title') })).toBeVisible()
    await expect(page.getByRole('link', { name: enT('nav.photos') })).toBeVisible()
  })

  test('the sign-in page offers the other language', async ({ page }) => {
    await open(page, '/login')
    await page.getByRole('button', { name: 'English' }).click()
    await expect(page.getByRole('heading', { name: enT('auth.signIn.title') })).toBeVisible()
    await expect(page.getByText(enT('app.disclaimer'))).toBeVisible()
    await page.getByRole('button', { name: zhT('meta.nativeName') }).click()
    await expect(page.getByRole('heading', { name: zhT('auth.signIn.title') })).toBeVisible()
  })

  test('the password can be changed, with errors shown at the fields', async ({ page }) => {
    await open(page, '/me', 'user')
    await page.getByRole('button', { name: zhT('me.security.password') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('me.changePassword.title') })
    await dialog.getByLabel(zhT('me.changePassword.current'), { exact: true }).fill('not it at all')
    await dialog
      .getByLabel(zhT('me.changePassword.new'), { exact: true })
      .fill('a new long passphrase')
    await dialog.getByLabel(zhT('me.changePassword.confirm')).fill('a new long passphrase')
    await dialog.getByRole('button', { name: zhT('me.changePassword.submit') }).click()
    await expect(dialog.getByText(zhT('errors.auth.password_incorrect'))).toBeVisible()
    await dialog
      .getByLabel(zhT('me.changePassword.current'), { exact: true })
      .fill('correct horse battery staple')
    await dialog.getByRole('button', { name: zhT('me.changePassword.submit') }).click()
    await expect(dialog).toBeHidden()
    await expect(page.getByText(zhT('me.changePassword.done'), { exact: true })).toBeVisible()
  })

  test('two-step verification can be turned on and off from Me', async ({ page }) => {
    await open(page, '/me', 'user')
    const row = page.getByRole('button', {
      name: new RegExp(zhT('me.security.totp').replace(/[()（）]/g, '.')),
    })
    await expect(row).toContainText(zhT('common.disabled'))
    await row.click()
    const dialog = page.getByRole('dialog')
    await expect(dialog.getByRole('img', { name: zhT('totp.qrLabel') })).toBeVisible()
    await dialog.getByLabel(zhT('common.digit', { n: 1 })).click()
    await page.keyboard.type('246810')
    await expect(dialog.getByRole('list', { name: zhT('totp.recoveryList') })).toBeVisible()
    await dialog.getByRole('button', { name: zhT('totp.saved') }).click()
    await expect(row).toContainText(zhT('common.enabled'))

    await row.click()
    await page
      .getByRole('dialog')
      .getByRole('button', { name: zhT('totp.turnOff') })
      .click()
    await page
      .getByRole('dialog')
      .getByLabel(zhT('totp.passwordLabel'), { exact: true })
      .fill('correct horse battery staple')
    await page
      .getByRole('dialog')
      .getByRole('button', { name: zhT('totp.turnOff') })
      .click()
    await expect(row).toContainText(zhT('common.disabled'))
  })

  test('notification channels switch on and off', async ({ page }) => {
    await open(page, '/me', 'admin')
    const email = page.getByRole('switch', { name: /Email/ })
    await expect(email).toHaveAttribute('aria-checked', 'false')
    await email.click()
    await expect(email).toHaveAttribute('aria-checked', 'true')
    await page.reload()
    await expect(page.getByRole('switch', { name: /Email/ })).toHaveAttribute(
      'aria-checked',
      'true',
    )
  })
})
