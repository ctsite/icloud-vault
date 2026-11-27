import { expect, mock, open, signIn, test, zhT } from './fixtures'

test.describe('a password an administrator set', () => {
  test('must be replaced before anything else, and nothing gets around it', async ({ page }) => {
    await open(page, '/settings/security')
    await signIn(page, 'qiang')
    await expect(page).toHaveURL(/\/required\?next=%2Fsettings%2Fsecurity$/)
    await expect(page.getByRole('heading', { name: zhT('Choose a new password') })).toBeVisible()

    // A deep link and the back button lead back here.
    await page.goto('/settings/accounts')
    await expect(page).toHaveURL(/\/required\?next=/)
    await page.goBack()
    await expect(page.getByRole('heading', { name: zhT('Choose a new password') })).toBeVisible()

    // The API refuses other calls.
    const status = await page.evaluate(async () => {
      const response = await fetch('/api/v1/accounts')
      return [response.status, ((await response.json()) as { code: string }).code]
    })
    expect(status).toEqual([403, 'auth.password_change_required'])

    // A wrong temporary password stays on the page with the reason at the field.
    const temporary = page.getByLabel(zhT('Temporary password'))
    await temporary.fill('not it at all')
    await page.getByLabel(zhT('New password'), { exact: true }).fill('a brand new sentence of mine')
    await page.getByLabel(zhT('Enter the new password again')).fill('a brand new sentence of mine')
    await page.getByRole('button', { name: zhT('Save and continue') }).click()
    await expect(temporary).toHaveAttribute('aria-invalid', 'true')

    await temporary.fill(mock.password)
    await page.getByRole('button', { name: zhT('Save and continue') }).click()
    await expect(page).toHaveURL(/\/settings\/security$/)
  })

  test('once replaced, says that the passkeys still sign in', async ({ page }) => {
    await open(page, '/settings/security', 'signed-out', 'passkey-qiang')
    await signIn(page, 'qiang')
    await page.getByLabel(zhT('Temporary password')).fill(mock.password)
    await page.getByLabel(zhT('New password'), { exact: true }).fill('a brand new sentence of mine')
    await page.getByLabel(zhT('Enter the new password again')).fill('a brand new sentence of mine')
    await page.getByRole('button', { name: zhT('Save and continue') }).click()
    await expect(page).toHaveURL(/\/settings\/security$/)
    await expect(
      page
        .getByText(
          zhT(
            '{count} passkeys still sign in as you. Remove any you don’t recognise in Sign-in and security.',
            { count: 1 },
          ),
        )
        .first(),
    ).toBeVisible()
  })

  test('can still sign out', async ({ page }) => {
    await open(page, '/login')
    await signIn(page, 'qiang')
    await expect(page.getByRole('heading', { name: zhT('Choose a new password') })).toBeVisible()
    await page.getByRole('button', { name: zhT('Sign out') }).click()
    await expect(page.getByRole('heading', { name: zhT('Sign in') })).toBeVisible()
  })

  test('works from the keyboard alone', async ({ page }) => {
    await open(page, '/login')
    await signIn(page, 'qiang')
    const heading = page.getByRole('heading', { name: zhT('Choose a new password') })
    await expect(heading).toBeVisible()
    await page.getByLabel(zhT('Temporary password')).focus()
    await page.keyboard.type(mock.password)
    await page.keyboard.press('Tab') // show-password button
    await page.keyboard.press('Tab')
    await page.keyboard.type('a brand new sentence of mine')
    await page.keyboard.press('Tab')
    await page.keyboard.press('Tab')
    await page.keyboard.type('a brand new sentence of mine')
    await page.keyboard.press('Enter')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
  })
})
