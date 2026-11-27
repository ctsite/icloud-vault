import { morning } from './admin-api'
import { enT, expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

test.describe('the audit log on a phone', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.install({ time: morning })
  })

  test('lists entries as cards with details on demand and filters that wrap', async ({ page }) => {
    await open(page, '/settings/audit', 'admin')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Audit log') })).toBeVisible()
    const cards = page.locator('main ol > li')
    await expect(cards.first()).toContainText(
      zhT('{actor} created an API token.', { actor: 'Ming Wang' }),
    )
    const toggle = cards.first().getByRole('button', { name: new RegExp(zhT('Details')) })
    expect((await toggle.boundingBox())?.height).toBeGreaterThanOrEqual(44)
    await toggle.tap()
    await expect(cards.first()).toContainText('token.create')
    const chip = page.getByRole('button', { name: zhT('Sign-ins'), exact: true })
    expect((await chip.boundingBox())?.height).toBeGreaterThanOrEqual(44)
    await chip.tap()
    await expect(cards.first()).toContainText(zhT('{actor} signed in.', { actor: 'Ming Wang' }))
    await expectNoHorizontalScroll(page)
    await scan(page)
  })
})

test.describe('the audit log on a phone, dark and in English', () => {
  test.use({ colorScheme: 'dark', locale: 'en-US' })
  test('lists entries as cards', async ({ page }) => {
    await page.clock.install({ time: morning })
    await open(page, '/settings/audit', 'admin')
    await expect(page.locator('main ol > li').first()).toContainText(
      enT('{actor} created an API token.', { actor: 'Ming Wang' }),
    )
    await expectNoHorizontalScroll(page)
    await scan(page)
  })
})
