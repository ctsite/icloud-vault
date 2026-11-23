import { expect, test } from './fixtures'

test('the site loads under the content security policy', async ({ page }) => {
  const response = await page.goto('/')
  expect(response?.headers()['content-security-policy']).toContain("script-src 'self'")
  await expect(page.getByText('Vault for iCloud', { exact: true })).toBeVisible()
})

test('the web app manifest and its icons are served from this origin', async ({ request }) => {
  const manifest = await request.get('/manifest.webmanifest')
  expect(manifest.ok()).toBe(true)
  const body = (await manifest.json()) as {
    name: string
    display: string
    icons: { src: string; purpose: string }[]
  }
  expect(body.name).toBe('Vault for iCloud')
  expect(body.display).toBe('standalone')
  expect(body.icons.some((icon) => icon.purpose === 'maskable')).toBe(true)
  for (const icon of body.icons) {
    expect(icon.src.startsWith('/')).toBe(true)
    expect((await request.get(icon.src)).ok(), icon.src).toBe(true)
  }
  expect((await request.get('/icons/apple-touch-icon.png')).ok()).toBe(true)
})
