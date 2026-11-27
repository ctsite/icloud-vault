import { signOutFromMenu, expect, mock, open, signIn, test, zhT } from './fixtures'

test.describe('signing in', () => {
  test('a wrong password shows the reason and the attempts left', async ({ page }) => {
    await open(page, '/')
    await expect(page).toHaveURL(/\/login$/)
    await signIn(page, 'hua', 'wrong password!')
    await expect(page.getByRole('alert')).toHaveText(
      zhT(
        'The user name or password is not right. {remainingAttempts} more failed tries lock sign-in for {lockMinutes} minutes.',
        { remainingAttempts: 4, lockMinutes: 15 },
      ),
    )
    await expect(page.getByLabel(zhT('Password'), { exact: true })).toHaveAttribute(
      'aria-invalid',
      'true',
    )
    await expect(page.getByLabel(zhT('Password'), { exact: true })).toBeFocused()
  })

  test('a user without two-step verification lands on Photos', async ({ page }) => {
    await open(page, '/login')
    await signIn(page, 'hua')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
    await expect(page).toHaveTitle(`${zhT('Photos')} · Vault for iCloud`)
  })

  test('two-step verification: wrong code, then the right one, back to the page asked for', async ({
    page,
  }) => {
    await open(page, '/settings/security')
    await expect(page).toHaveURL(/\/login\?next=%2Fsettings%2Fsecurity$/)
    await signIn(page, 'meiling')
    await expect(page).toHaveURL(/\/login\/totp\?next=%2Fsettings%2Fsecurity$/)
    await expect(page.getByRole('heading', { name: zhT('Two-step verification') })).toBeVisible()
    const first = page.getByLabel(zhT('Digit {n}', { n: 1 }))
    await expect(first).toBeFocused()
    await page.keyboard.type('135790')
    await expect(page.getByRole('alert')).toHaveText(
      zhT('That code is wrong or has expired. Check the current digits in the app and try again.'),
    )
    await expect(first).toHaveValue('')
    await first.focus()
    await page.keyboard.type(mock.totp)
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Sign-in and security') }),
    ).toBeVisible()
    await expect(page).toHaveURL(/\/settings\/security$/)
  })

  test('pasting the code fills all six boxes', async ({ page }) => {
    await open(page, '/login')
    await signIn(page, 'meiling')
    const first = page.getByLabel(zhT('Digit {n}', { n: 1 }))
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
    await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
  })

  test('a recovery code works once, and "use another account" signs out', async ({ page }) => {
    await open(page, '/login')
    await signIn(page, 'meiling')
    await page.getByRole('button', { name: zhT('Use a recovery code') }).click()
    await expect(page.getByLabel(zhT('Recovery code'))).toBeFocused()
    await page.getByLabel(zhT('Recovery code')).fill('ZT6R-8CJE')
    await page.getByRole('button', { name: zhT('Verify'), exact: true }).click()
    await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()

    await signOutFromMenu(page, zhT)
    await expect(page).toHaveURL(/\/login$/)
    await signIn(page, 'meiling')
    await page.getByRole('button', { name: zhT('Use a recovery code') }).click()
    await page.getByLabel(zhT('Recovery code')).fill('ZT6R-8CJE')
    await page.getByRole('button', { name: zhT('Verify'), exact: true }).click()
    await expect(page.getByRole('alert')).toHaveText(
      zhT('That recovery code is wrong or has been used.'),
    )
    await page.getByRole('button', { name: zhT('Use another account') }).click()
    await expect(page).toHaveURL(/\/login$/)
  })
})
