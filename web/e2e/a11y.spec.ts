import { expect, mock, open, scan, signIn, test, zhT } from './fixtures'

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

test.describe('accessibility of open menus, dialogs and the remaining pages', () => {
  test('the user menu', async ({ page }) => {
    await open(page, '/', 'admin')
    await page.getByRole('button', { name: /Meiling Chen/ }).click()
    await expect(page.getByRole('menu')).toBeVisible()
    await scan(page)
  })

  test('the account filter', async ({ page }) => {
    await open(page, '/', 'super-admin')
    await page.getByRole('button', { name: new RegExp(zhT('shell.accountFilterLabel')) }).click()
    await expect(page.getByRole('menu')).toBeVisible()
    await scan(page)
  })

  test('the language dialog', async ({ page }) => {
    await open(page, '/me', 'admin')
    await page.getByRole('button', { name: new RegExp(zhT('me.preferences.language')) }).click()
    await expect(page.getByRole('dialog')).toBeVisible()
    await scan(page)
  })

  test('setup steps 3 and 4', async ({ page }) => {
    await open(page, '/setup', 'first-run')
    await page.getByLabel(zhT('setup.code.label')).fill(mock.setupCode)
    await page.getByRole('button', { name: zhT('setup.code.submit') }).click()
    await page.getByLabel(zhT('setup.admin.username'), { exact: true }).fill('ming')
    await page.getByLabel(zhT('setup.admin.displayName')).fill('Ming Wang')
    await page.getByLabel(zhT('setup.admin.password'), { exact: true }).fill(mock.password)
    await page.getByLabel(zhT('setup.admin.confirm')).fill(mock.password)
    await page.getByRole('button', { name: zhT('setup.admin.submit') }).click()
    await expect(page.getByRole('img', { name: zhT('totp.qrLabel') })).toBeVisible()
    await scan(page)
    await page.getByRole('button', { name: zhT('setup.totp.skip') }).click()
    await expect(
      page.getByRole('heading', { name: zhT('setup.icloud.notBuiltTitle') }),
    ).toBeVisible()
    await scan(page)
  })

  test('the forbidden and not-found pages', async ({ page }) => {
    await open(page, '/admin', 'user')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('forbidden.title') }),
    ).toBeVisible()
    await scan(page)
    await page.goto('/nowhere')
    await expect(page.getByRole('heading', { level: 1, name: zhT('notFound.title') })).toBeVisible()
    await scan(page)
  })

  test('an opened select on the design-system page, under the policy', async ({ page }) => {
    await open(page, '/design-system')
    const select = page.getByRole('combobox').first()
    await select.click()
    const listbox = page.getByRole('listbox')
    await expect(listbox).toBeVisible()
    await scan(page, { modalListbox: true })
    await listbox.getByRole('option').nth(1).click()
    await expect(listbox).toBeHidden()
    await expect(select).not.toHaveText('')
  })
})
