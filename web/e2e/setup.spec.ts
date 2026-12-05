import { expect, mock, open, openAvatarMenu, test, zhT } from './fixtures'

test('first-run setup: code, super administrator, two-step verification, iCloud account', async ({
  page,
}) => {
  await open(page, '/', 'first-run')
  await expect(page).toHaveURL(/\/setup$/)
  await expect(
    page.getByRole('heading', { name: zhT('Welcome to Vault for iCloud') }),
  ).toBeVisible()
  const steps = page.getByRole('list', { name: zhT('Setup steps') })
  await expect(steps.getByRole('listitem').nth(0)).toHaveAttribute('aria-current', 'step')

  await page.getByLabel(zhT('Setup code')).fill('AAAA-BBBB-CCCC')
  await page.getByRole('button', { name: zhT('Continue') }).click()
  await expect(
    page.getByText(
      zhT('That setup code is not right. Copy it again from the container log or the QTS page.'),
    ),
  ).toBeVisible()
  await page.getByLabel(zhT('Setup code')).fill(mock.setupCode)
  await page.getByRole('button', { name: zhT('Continue') }).click()

  await expect(page).toHaveURL(/\/setup\/admin$/)
  await expect(
    page.getByText(zhT('This account manages every user and iCloud account')),
  ).toBeVisible()
  await page.getByLabel(zhT('User name'), { exact: true }).fill('ming')
  await page.getByLabel(zhT('Display name')).fill('Ming Wang')
  // Any password that is not empty is accepted; the meter only advises.
  await page.getByLabel(zhT('Password'), { exact: true }).fill('short')
  await expect(page.getByText(zhT('Strength: weak'))).toBeVisible()
  await page.getByLabel(zhT('Password'), { exact: true }).fill('')
  await page.getByRole('button', { name: zhT('Create and continue') }).click()
  await expect(page.getByText(zhT('Enter a password.'))).toBeVisible()
  await page.getByLabel(zhT('Password'), { exact: true }).fill('Correct-Horse-Battery-Staple-42')
  await page.getByLabel(zhT('Enter the password again')).fill('Correct-Horse-Battery-Staple-4')
  await expect(page.getByText(zhT("The passwords don't match"))).toBeVisible()
  await page.getByLabel(zhT('Enter the password again')).fill('Correct-Horse-Battery-Staple-42')
  await expect(page.getByText(zhT('The passwords match'))).toBeVisible()
  await page.getByRole('button', { name: zhT('Create and continue') }).click()

  await expect(page).toHaveURL(/\/setup\/totp$/)
  await expect(
    page.getByRole('img', { name: zhT('QR code for two-step verification') }),
  ).toBeVisible()
  await page.getByLabel(zhT('Digit {n}', { n: 1 })).click()
  await page.keyboard.type(mock.totp)
  await expect(
    page.getByRole('list', { name: zhT('Recovery codes') }).getByRole('listitem'),
  ).toHaveCount(8)
  await page.getByRole('button', { name: zhT("I've saved them") }).click()

  await expect(page).toHaveURL(/\/setup\/icloud$/)
  await expect(
    page.getByRole('heading', { level: 2, name: zhT('Link an iCloud account') }),
  ).toBeVisible()
  await page.getByRole('button', { name: zhT('Skip for now and go to Photos') }).click()

  await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
  await openAvatarMenu(page, zhT)
  await expect(
    page
      .getByRole('dialog', { name: zhT('Settings and account') })
      .getByText(new RegExp(zhT('Super administrator'))),
  ).toBeVisible()
  await page.keyboard.press('Escape')

  // Setup is over: the setup pages now lead to Photos.
  await page.goto('/setup')
  await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
  await page.goto('/settings/security')
  await expect(
    page.getByRole('button', {
      name: new RegExp(zhT('Two-step verification (TOTP)').replace(/[()（）]/g, '.')),
    }),
  ).toContainText(zhT('On'))
})
