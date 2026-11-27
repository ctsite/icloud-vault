import { enT, expect, mock, open, openAvatarMenu, test, zhT } from './fixtures'

test.describe('preferences', () => {
  test('the theme follows the system, can be switched, and stays after a reload', async ({
    page,
  }) => {
    await page.emulateMedia({ colorScheme: 'dark' })
    await open(page, '/settings/appearance', 'admin')
    const html = page.locator('html')
    await expect(html).toHaveClass(/dark/)
    const appearance = page.getByRole('radiogroup', { name: zhT('Appearance') })
    await appearance.getByRole('radio', { name: zhT('Light'), exact: true }).check()
    await expect(html).not.toHaveClass(/dark/)
    expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(
      'rgb(247, 248, 248)',
    )
    await page.reload()
    await expect(html).not.toHaveClass(/dark/)
    await expect(appearance.getByRole('radio', { name: zhT('Light'), exact: true })).toBeChecked()
    await appearance.getByRole('radio', { name: zhT('Dark'), exact: true }).check()
    await expect(html).toHaveClass(/dark/)
    expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(
      'rgb(19, 22, 23)',
    )
  })

  test('the theme is saved for the user, not just this browser', async ({ page, context }) => {
    await open(page, '/settings/appearance', 'admin')
    await page
      .getByRole('radiogroup', { name: zhT('Appearance') })
      .getByRole('radio', { name: zhT('Dark'), exact: true })
      .check()
    // Forget this browser's copy; the server's preference applies again on load.
    await page.evaluate(() => window.localStorage.clear())
    await page.reload()
    await expect(page.locator('html')).toHaveClass(/dark/)
    await context.clearCookies()
  })

  test('the avatar menu switches the theme where it is', async ({ page }) => {
    await open(page, '/', 'user')
    await openAvatarMenu(page, zhT)
    await page.getByRole('radio', { name: zhT('Dark'), exact: true }).click()
    await expect(page.locator('html')).toHaveClass(/dark/)
  })

  test('the language switches in Appearance and language, and stays', async ({ page }) => {
    await open(page, '/settings/appearance', 'admin')
    await expect(page.locator('html')).toHaveAttribute('lang', 'zh-TW')
    await page.getByRole('main').getByRole('radio', { name: 'English' }).click()
    await expect(page.locator('html')).toHaveAttribute('lang', 'en')
    await expect(
      page.getByRole('heading', { level: 1, name: enT('Appearance and language') }),
    ).toBeVisible()
    await page.reload()
    await expect(
      page.getByRole('heading', { level: 1, name: enT('Appearance and language') }),
    ).toBeVisible()
    await expect(page.getByRole('link', { name: enT('Back to photos') })).toBeVisible()
  })

  test('reduce transparency makes the glass solid, and this browser keeps it', async ({ page }) => {
    await open(page, '/settings/appearance', 'user')
    const html = page.locator('html')
    const bar = page.getByRole('link', { name: zhT('Back to photos') }).locator('..')
    const blur = () => bar.evaluate((el) => getComputedStyle(el).backdropFilter)
    expect(await blur()).toContain('blur')
    await page.getByRole('radio', { name: zhT('Reduce transparency'), exact: true }).check()
    await expect(html).toHaveClass(/no-glass/)
    expect(await blur()).toBe('none')
    expect(await bar.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe(
      'rgb(255, 255, 255)',
    )
    // Before the first paint, after a reload (theme-init.js).
    await page.reload()
    await expect(html).toHaveClass(/no-glass/)
    await expect(
      page.getByRole('radio', { name: zhT('Reduce transparency'), exact: true }),
    ).toBeChecked()
    await page
      .getByRole('radio', { name: zhT('System'), exact: true })
      .last()
      .check()
    await expect(html).not.toHaveClass(/no-glass/)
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
    await open(page, '/settings/security', 'user')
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

  test('a new password says how many passkeys still sign in', async ({ page }) => {
    await open(page, '/settings/security', 'admin', 'passkeys')
    await page.getByRole('button', { name: zhT('Change password') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Change password') })
    await dialog
      .getByLabel(zhT('Current password'), { exact: true })
      .fill('correct horse battery staple')
    await dialog.getByLabel(zhT('New password'), { exact: true }).fill('a new long passphrase')
    await dialog.getByLabel(zhT('Enter the new password again')).fill('a new long passphrase')
    await dialog.getByRole('button', { name: zhT('Change password') }).click()
    await expect(dialog).toBeHidden()
    await expect(
      page
        .getByText(
          zhT(
            '{count} passkeys still sign in as you. Remove any you don’t recognise in Sign-in and security.',
            { count: 2 },
          ),
        )
        .first(),
    ).toBeVisible()
  })

  test('two-step verification can be turned on and off in Sign-in and security', async ({
    page,
  }) => {
    await open(page, '/settings/security', 'user')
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
    // Shared channels are off until the person turns them on, administrators too.
    await open(page, '/settings/notifications', 'admin')
    const ntfy = page.getByRole('switch', { name: /ntfy/ })
    await expect(ntfy).toHaveAttribute('aria-checked', 'false')
    await ntfy.click()
    await expect(ntfy).toHaveAttribute('aria-checked', 'true')
    await page.reload()
    await expect(page.getByRole('switch', { name: /ntfy/ })).toHaveAttribute('aria-checked', 'true')
    // A topic of one's own: saved, and the channel stays on.
    const topic = page.getByRole('textbox', { name: zhT('Your ntfy topic') })
    await topic.fill('meiling-phone')
    await page.getByRole('button', { name: zhT('Save'), exact: true }).click()
    await expect(page.getByText(zhT('To {address}', { address: 'meiling-phone' }))).toBeVisible()
  })
})

for (const [name, feature, value] of [
  ['reduced transparency', 'prefers-reduced-transparency', 'reduce'],
  ['more contrast', 'prefers-contrast', 'more'],
] as const) {
  test.describe(`the system asks for ${name}`, () => {
    test('the bars are solid, whatever is chosen here', async ({ page }) => {
      await open(page, '/', 'user')
      const nav = page.getByRole('navigation', { name: zhT('Main') }).locator('..')
      expect(await nav.evaluate((el) => getComputedStyle(el).backdropFilter)).toContain('blur')
      const cdp = await page.context().newCDPSession(page)
      await cdp.send('Emulation.setEmulatedMedia', { features: [{ name: feature, value }] })
      await expect
        .poll(() => nav.evaluate((el) => getComputedStyle(el).backdropFilter))
        .toBe('none')
      expect(await nav.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe(
        'rgb(255, 255, 255)',
      )
    })
  })
}

test('a browser that cannot blur gets solid bars (the stylesheet says so)', async ({ page }) => {
  // @supports cannot be faked from a script; check the rule that does it is there.
  await open(page, '/', 'user')
  const rule = await page.evaluate(() => {
    for (const sheet of Array.from(document.styleSheets)) {
      let rules: CSSRuleList
      try {
        rules = sheet.cssRules
      } catch {
        continue
      }
      for (const r of Array.from(rules)) {
        if (r instanceof CSSSupportsRule && r.conditionText.includes('backdrop-filter')) {
          return r.cssText
        }
      }
    }
    return null
  })
  expect(rule).toContain('--glass-regular: var(--glass-solid)')
})
