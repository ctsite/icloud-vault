import { expect, mock, open, test, zhT } from './fixtures'

test('first-run setup: code, super administrator, two-step verification, iCloud account', async ({
  page,
}) => {
  await open(page, '/', 'first-run')
  await expect(page).toHaveURL(/\/setup$/)
  await expect(page.getByRole('heading', { name: zhT('setup.code.title') })).toBeVisible()
  const steps = page.getByRole('list', { name: zhT('setup.stepsLabel') })
  await expect(steps.getByRole('listitem').nth(0)).toHaveAttribute('aria-current', 'step')

  await page.getByLabel(zhT('setup.code.label')).fill('AAAA-BBBB-CCCC')
  await page.getByRole('button', { name: zhT('setup.code.submit') }).click()
  await expect(page.getByText(zhT('errors.setup.code_invalid'))).toBeVisible()
  await page.getByLabel(zhT('setup.code.label')).fill(mock.setupCode)
  await page.getByRole('button', { name: zhT('setup.code.submit') }).click()

  await expect(page).toHaveURL(/\/setup\/admin$/)
  await expect(page.getByText(zhT('setup.admin.seesAllTitle'))).toBeVisible()
  await page.getByLabel(zhT('setup.admin.username'), { exact: true }).fill('ming')
  await page.getByLabel(zhT('setup.admin.displayName')).fill('Ming Wang')
  await page.getByLabel(zhT('setup.admin.password'), { exact: true }).fill('short pass')
  await expect(
    page.getByText(zhT('password.strength', { level: zhT('password.level.tooShort') })),
  ).toBeVisible()
  await page.getByRole('button', { name: zhT('setup.admin.submit') }).click()
  await expect(page.getByText(zhT('errors.password.too_short', { min: 12 }))).toBeVisible()
  await page
    .getByLabel(zhT('setup.admin.password'), { exact: true })
    .fill('Correct-Horse-Battery-Staple-42')
  await page.getByLabel(zhT('setup.admin.confirm')).fill('Correct-Horse-Battery-Staple-4')
  await expect(page.getByText(zhT('setup.admin.mismatch'))).toBeVisible()
  await page.getByLabel(zhT('setup.admin.confirm')).fill('Correct-Horse-Battery-Staple-42')
  await expect(page.getByText(zhT('setup.admin.match'))).toBeVisible()
  await page.getByRole('button', { name: zhT('setup.admin.submit') }).click()

  await expect(page).toHaveURL(/\/setup\/totp$/)
  await expect(page.getByRole('img', { name: zhT('totp.qrLabel') })).toBeVisible()
  await page.getByLabel(zhT('common.digit', { n: 1 })).click()
  await page.keyboard.type(mock.totp)
  await expect(
    page.getByRole('list', { name: zhT('totp.recoveryList') }).getByRole('listitem'),
  ).toHaveCount(8)
  await page.getByRole('button', { name: zhT('totp.saved') }).click()

  await expect(page).toHaveURL(/\/setup\/icloud$/)
  await expect(page.getByRole('heading', { name: zhT('setup.icloud.notBuiltTitle') })).toBeVisible()
  await page.getByRole('button', { name: zhT('setup.icloud.finish') }).click()

  await expect(page.getByRole('heading', { level: 1, name: zhT('nav.photos') })).toBeVisible()
  const sidebar = page.getByRole('complementary')
  await expect(sidebar.getByText(zhT('role.super_admin'))).toBeVisible()

  // Setup is over: the setup pages now lead to Photos.
  await page.goto('/setup')
  await expect(page.getByRole('heading', { level: 1, name: zhT('nav.photos') })).toBeVisible()
  await page.goto('/me')
  await expect(
    page.getByRole('button', {
      name: new RegExp(zhT('me.security.totp').replace(/[()（）]/g, '.')),
    }),
  ).toContainText(zhT('common.enabled'))
})
