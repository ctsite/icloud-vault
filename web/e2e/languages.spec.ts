import { expect, open, test, zhT } from './fixtures'

test.describe('translation files load on demand', () => {
  test.describe('an English browser', () => {
    test.use({ locale: 'en-US' })

    test('does not download the Traditional Chinese file', async ({ page }) => {
      const requests: string[] = []
      page.on('request', (request) => requests.push(new URL(request.url()).pathname))
      await open(page, '/login')
      await expect(page.getByRole('heading', { name: 'Sign in' })).toBeVisible()
      expect(requests.filter((path) => path.includes('zh-TW'))).toEqual([])
      // Choosing the language loads it then.
      await page.getByRole('button', { name: zhT('@language') }).click()
      await expect(page.getByRole('heading', { name: zhT('Sign in') })).toBeVisible()
      expect(requests.some((path) => path.includes('zh-TW'))).toBe(true)
    })
  })

  test('a Traditional Chinese browser sees Chinese from the first paint', async ({ page }) => {
    await open(page, '/login')
    await expect(page.getByRole('heading', { name: zhT('Sign in') })).toBeVisible()
    await expect(page.locator('html')).toHaveAttribute('lang', 'zh-TW')
  })
})
