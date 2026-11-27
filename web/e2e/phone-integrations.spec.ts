import { morning } from './admin-api'
import { enT, expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

test.describe('integrations on a phone', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.install({ time: morning })
  })

  test('shows webhooks, deliveries and tokens as cards', async ({ page }) => {
    await open(page, '/settings/integrations', 'super-admin')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Integrations') })).toBeVisible()
    const log = page.getByRole('list', { name: zhT('Delivery log') })
    await expect(log.getByRole('listitem')).toHaveCount(6)
    const again = log
      .getByRole('listitem')
      .first()
      .getByRole('button', { name: /sync\.completed/ })
    expect((await again.boundingBox())?.height).toBeGreaterThanOrEqual(44)
    const tokens = page.getByRole('list', { name: zhT('API tokens') })
    await expect(tokens.getByRole('listitem')).toHaveCount(3)
    await page.getByRole('link', { name: /Family frame/ }).tap()
    await expect(page.getByRole('region', { name: 'Family frame' })).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('creates a token in a bottom sheet', async ({ page }) => {
    await open(page, '/settings/integrations', 'super-admin')
    await page.getByRole('button', { name: zhT('Create token') }).tap()
    const sheet = page.getByRole('dialog', { name: zhT('Create token') })
    await sheet.getByLabel(zhT('Name')).fill('Phone')
    await sheet.getByRole('checkbox', { name: "Ming's iCloud", exact: true }).check()
    await scan(page)
    await sheet.getByRole('button', { name: zhT('Create token') }).tap()
    await expect(page.getByLabel(zhT('The new token'))).toHaveValue(/^icv_/)
    await expectNoHorizontalScroll(page)
  })
})

test.describe('integrations on a phone, dark and in English', () => {
  test.use({ colorScheme: 'dark', locale: 'en-US' })
  test('shows webhooks, deliveries and tokens as cards', async ({ page }) => {
    await page.clock.install({ time: morning })
    await open(page, '/settings/integrations', 'super-admin')
    await expect(page.getByRole('heading', { level: 1, name: enT('Integrations') })).toBeVisible()
    await expect(
      page.getByRole('list', { name: enT('Delivery log') }).getByRole('listitem'),
    ).toHaveCount(6)
    await expectNoHorizontalScroll(page)
    await scan(page)
  })
})
