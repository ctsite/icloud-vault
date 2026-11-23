import { expect, test } from './fixtures'

test('the site loads under the content security policy', async ({ page }) => {
  const response = await page.goto('/')
  expect(response?.headers()['content-security-policy']).toContain("script-src 'self'")
  await expect(page.getByText('Vault for iCloud')).toBeVisible()
})
