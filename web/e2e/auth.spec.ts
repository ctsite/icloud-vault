import { expect, mock, open, signIn, test, zhT } from './fixtures'

test.describe('signing in', () => {
  test('a wrong password shows the reason and the attempts left', async ({ page }) => {
    await open(page, '/')
    await expect(page).toHaveURL(/\/login$/)
    await signIn(page, 'hua', 'wrong password!')
    await expect(page.getByRole('alert')).toHaveText(
      zhT('errors.auth.invalid_credentials_other', { count: 4, lockMinutes: 15 }),
    )
    await expect(page.getByLabel(zhT('auth.signIn.password'), { exact: true })).toHaveAttribute(
      'aria-invalid',
      'true',
    )
    await expect(page.getByLabel(zhT('auth.signIn.password'), { exact: true })).toBeFocused()
  })

  test('a user without two-step verification lands on Photos', async ({ page }) => {
    await open(page, '/login')
    await signIn(page, 'hua')
    await expect(page.getByRole('heading', { level: 1, name: zhT('nav.photos') })).toBeVisible()
    await expect(page).toHaveTitle(`${zhT('nav.photos')} · Vault for iCloud`)
  })

  test('two-step verification: wrong code, then the right one, back to the page asked for', async ({
    page,
  }) => {
    await open(page, '/me')
    await expect(page).toHaveURL(/\/login\?next=%2Fme$/)
    await signIn(page, 'meiling')
    await expect(page).toHaveURL(/\/login\/totp\?next=%2Fme$/)
    await expect(page.getByRole('heading', { name: zhT('auth.totp.title') })).toBeVisible()
    const first = page.getByLabel(zhT('common.digit', { n: 1 }))
    await expect(first).toBeFocused()
    await page.keyboard.type('135790')
    await expect(page.getByRole('alert')).toHaveText(zhT('errors.auth.totp_invalid'))
    await expect(first).toHaveValue('')
    await first.focus()
    await page.keyboard.type(mock.totp)
    await expect(page.getByRole('heading', { level: 1, name: zhT('me.title') })).toBeVisible()
    await expect(page).toHaveURL(/\/me$/)
  })

  test('pasting the code fills all six boxes', async ({ page }) => {
    await open(page, '/login')
    await signIn(page, 'meiling')
    const first = page.getByLabel(zhT('common.digit', { n: 1 }))
    await first.evaluate(
      (input, code) => {
        const data = new DataTransfer()
        data.setData('text/plain', code)
        input.dispatchEvent(
          new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }),
        )
      },
      `${mock.totp.slice(0, 3)} ${mock.totp.slice(3)}`,
    )
    await expect(page.getByRole('heading', { level: 1, name: zhT('nav.photos') })).toBeVisible()
  })

  test('a recovery code works once, and "use another account" signs out', async ({ page }) => {
    await open(page, '/login')
    await signIn(page, 'meiling')
    await page.getByRole('button', { name: zhT('auth.totp.useRecovery') }).click()
    await expect(page.getByLabel(zhT('auth.totp.recoveryLabel'))).toBeFocused()
    await page.getByLabel(zhT('auth.totp.recoveryLabel')).fill('ZT6R-8CJE')
    await page.getByRole('button', { name: zhT('auth.totp.submit'), exact: true }).click()
    await expect(page.getByRole('heading', { level: 1, name: zhT('nav.photos') })).toBeVisible()

    await page.getByRole('button', { name: zhT('nav.signOut') }).click()
    await expect(page).toHaveURL(/\/login$/)
    await signIn(page, 'meiling')
    await page.getByRole('button', { name: zhT('auth.totp.useRecovery') }).click()
    await page.getByLabel(zhT('auth.totp.recoveryLabel')).fill('ZT6R-8CJE')
    await page.getByRole('button', { name: zhT('auth.totp.submit'), exact: true }).click()
    await expect(page.getByRole('alert')).toHaveText(zhT('errors.auth.recovery_code_invalid'))
    await page.getByRole('button', { name: zhT('auth.totp.back') }).click()
    await expect(page).toHaveURL(/\/login$/)
  })
})
