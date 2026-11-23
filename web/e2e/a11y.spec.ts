import AxeBuilder from '@axe-core/playwright'

import { expect, mock, open, signIn, test, zhT } from './fixtures'

const screens: [string, string, 'signed-out' | 'first-run' | 'user' | 'admin', string][] = [
  ['sign-in', '/login', 'signed-out', 'auth.signIn.title'],
  ['setup code', '/setup', 'first-run', 'setup.code.title'],
  ['photos', '/', 'admin', 'nav.photos'],
  ['albums', '/albums', 'admin', 'nav.albums'],
  ['search', '/search', 'user', 'nav.search'],
  ['me', '/me', 'admin', 'me.title'],
  ['overview', '/admin', 'admin', 'nav.overview'],
  ['design system', '/design-system', 'signed-out', 'nav.photos'],
]

async function scan(page: import('@playwright/test').Page) {
  const results = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'])
    .analyze()
  const summary = results.violations.map(
    (v) =>
      `${v.id} (${v.impact}): ${v.nodes
        .map((n) => n.target.join(' '))
        .slice(0, 4)
        .join(' | ')}`,
  )
  expect(summary).toEqual([])
}

for (const dark of [false, true]) {
  test.describe(`accessibility, ${dark ? 'dark' : 'light'}`, () => {
    test.use({ colorScheme: dark ? 'dark' : 'light' })

    for (const [name, path, scenario, title] of screens) {
      test(name, async ({ page }) => {
        await open(page, path, scenario)
        if (name === 'design system') await expect(page.locator('#components')).toBeVisible()
        else await expect(page.getByRole('heading', { name: zhT(title) }).first()).toBeVisible()
        await scan(page)
      })
    }

    test('two-step verification', async ({ page }) => {
      await open(page, '/login')
      await signIn(page, 'meiling')
      await expect(page.getByRole('heading', { name: zhT('auth.totp.title') })).toBeVisible()
      await scan(page)
    })

    test('sign-in error', async ({ page }) => {
      await open(page, '/login')
      await signIn(page, 'hua', 'nope nope nope')
      await expect(page.getByRole('alert')).toBeVisible()
      await scan(page)
    })

    test('setup administrator', async ({ page }) => {
      await open(page, '/setup', 'first-run')
      await page.getByLabel(zhT('setup.code.label')).fill(mock.setupCode)
      await page.getByRole('button', { name: zhT('setup.code.submit') }).click()
      await expect(page.getByRole('heading', { name: zhT('setup.admin.title') })).toBeVisible()
      await scan(page)
    })

    test('notification centre', async ({ page }) => {
      await open(page, '/', 'admin')
      await page
        .getByRole('button', { name: zhT('shell.bellWithCount_other', { count: 3 }) })
        .click()
      await expect(page.getByRole('dialog', { name: zhT('notifications.title') })).toBeVisible()
      await scan(page)
    })

    test('two-step verification setup dialog', async ({ page }) => {
      await open(page, '/me', 'user')
      await page
        .getByRole('button', {
          name: new RegExp(zhT('me.security.totp').replace(/[()（）]/g, '.')),
        })
        .click()
      await expect(page.getByRole('img', { name: zhT('totp.qrLabel') })).toBeVisible()
      await scan(page)
    })
  })
}
