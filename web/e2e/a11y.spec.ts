import { expect, mock, open, scan, signIn, test, zhT } from './fixtures'

const screens: [string, string, 'signed-out' | 'first-run' | 'user' | 'admin', string][] = [
  ['sign-in', '/login', 'signed-out', 'Sign in'],
  ['setup code', '/setup', 'first-run', 'Welcome to Vault for iCloud'],
  ['photos', '/', 'admin', 'Photos'],
  ['albums', '/albums', 'admin', 'Albums'],
  ['search', '/search', 'user', 'Search'],
  ['me', '/me', 'admin', 'Me'],
  ['overview', '/admin', 'admin', 'Overview'],
  ['design system', '/design-system', 'signed-out', 'Photos'],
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
      await expect(page.getByRole('heading', { name: zhT('Two-step verification') })).toBeVisible()
      await scan(page)
    })

    test('new password required', async ({ page }) => {
      await open(page, '/login')
      await signIn(page, 'qiang')
      await expect(page.getByRole('heading', { name: zhT('Choose a new password') })).toBeVisible()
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
      await page.getByLabel(zhT('Setup code')).fill(mock.setupCode)
      await page.getByRole('button', { name: zhT('Continue') }).click()
      await expect(
        page.getByRole('heading', { name: zhT('Create the super administrator') }),
      ).toBeVisible()
      await scan(page)
    })

    test('notification centre', async ({ page }) => {
      await open(page, '/', 'admin')
      await page
        .getByRole('button', { name: zhT('Notifications, {count} need attention', { count: 3 }) })
        .click()
      await expect(page.getByRole('dialog', { name: zhT('Notifications') })).toBeVisible()
      await scan(page)
    })

    test('two-step verification setup dialog', async ({ page }) => {
      await open(page, '/me', 'user')
      await page
        .getByRole('button', {
          name: new RegExp(zhT('Two-step verification (TOTP)').replace(/[()（）]/g, '.')),
        })
        .click()
      // The password prompt first (the sign-in is not recent), then the QR code.
      await expect(page.getByText(zhT('Enter your password again to continue.'))).toBeVisible()
      await scan(page)
      await page.getByLabel(zhT('Password'), { exact: true }).fill(mock.password)
      await page.getByRole('button', { name: zhT('Continue') }).click()
      await expect(
        page.getByRole('img', { name: zhT('QR code for two-step verification') }),
      ).toBeVisible()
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
    // Desktops filter the timeline with chips under its title.
    const chip = page
      .getByRole('group', { name: zhT('Filter by iCloud account') })
      .getByRole('button', { name: "Hua's iCloud", exact: true })
    await chip.click()
    await expect(chip).toHaveAttribute('aria-pressed', 'true')
    await scan(page)
  })

  test('the language dialog', async ({ page }) => {
    await open(page, '/me', 'admin')
    await page.getByRole('button', { name: new RegExp(zhT('Language')) }).click()
    await expect(page.getByRole('dialog')).toBeVisible()
    await scan(page)
  })

  test('setup steps 3 and 4', async ({ page }) => {
    await open(page, '/setup', 'first-run')
    await page.getByLabel(zhT('Setup code')).fill(mock.setupCode)
    await page.getByRole('button', { name: zhT('Continue') }).click()
    await page.getByLabel(zhT('User name'), { exact: true }).fill('ming')
    await page.getByLabel(zhT('Display name')).fill('Ming Wang')
    await page.getByLabel(zhT('Password'), { exact: true }).fill(mock.password)
    await page.getByLabel(zhT('Enter the password again')).fill(mock.password)
    await page.getByRole('button', { name: zhT('Create and continue') }).click()
    await expect(
      page.getByRole('img', { name: zhT('QR code for two-step verification') }),
    ).toBeVisible()
    await scan(page)
    await page.getByRole('button', { name: zhT('Skip for now, set it up later under Me') }).click()
    await expect(
      page.getByRole('heading', { level: 2, name: zhT('Link an iCloud account') }),
    ).toBeVisible()
    await scan(page)
  })

  test('the forbidden and not-found pages', async ({ page }) => {
    await open(page, '/admin', 'user')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Only administrators can see this page') }),
    ).toBeVisible()
    await scan(page)
    await page.goto('/nowhere')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Page not found') })).toBeVisible()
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
