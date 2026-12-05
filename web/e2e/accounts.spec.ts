import { accountRow, detailFlow, listFlow } from './accounts-flows'
import { enT, expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

test.describe('iCloud accounts list', () => {
  test('shows every account, live, with its filter, search and row actions', async ({ page }) => {
    await listFlow(page, zhT, 'zh-TW')
  })

  test('turns an account off and removes one from the row menu, by keyboard', async ({ page }) => {
    await open(page, '/settings/accounts', 'admin')
    const ming = accountRow(page, 'ming.wang@example.com')
    const menu = ming.getByRole('button', {
      name: zhT('More actions for {name}', { name: "Ming's iCloud" }),
    })
    await menu.focus()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('menuitem', { name: zhT('Sync now') })).toBeVisible()
    await page.getByRole('menuitem', { name: zhT('Turn off…') }).focus()
    await page.keyboard.press('Enter')
    const off = page.getByRole('alertdialog', {
      name: zhT('Turn off {name}?', { name: "Ming's iCloud" }),
    })
    await expect(off).toBeVisible()
    await scan(page)
    await page.keyboard.press('Tab')
    await expect(off.getByRole('button', { name: zhT('Turn off') })).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(
      page.getByText(zhT('{name} is turned off.', { name: "Ming's iCloud" }), { exact: true }),
    ).toBeVisible()
    await expect(ming.getByText(zhT('Disabled', {}, 'status'), { exact: true })).toBeVisible()
    await expect(ming.getByRole('button', { name: zhT('Turn on') })).toBeVisible()

    const old = accountRow(page, 'ming.old@example.com')
    await old
      .getByRole('button', { name: zhT('More actions for {name}', { name: "Ming's old iCloud" }) })
      .click()
    await page.getByRole('menuitem', { name: zhT('Remove…') }).click()
    const remove = page.getByRole('dialog', {
      name: zhT('Remove {name}?', { name: "Ming's old iCloud" }),
    })
    // The folder is named once the preview of the removal has come.
    await expect(
      remove.getByText(
        zhT('The files in {path} stay. Delete them there if you no longer want them.', {
          path: '/icloud/ming/ming.old@example.com',
        }),
      ),
    ).toBeVisible()
    const confirm = remove.getByRole('button', { name: zhT('Remove iCloud account') })
    await expect(confirm).toBeDisabled()
    await scan(page)
    await remove
      .getByLabel(zhT('Type the name, {name}, to confirm', { name: "Ming's old iCloud" }))
      .fill("Ming's old iCloud")
    await confirm.click()
    await expect(
      page.getByText(zhT('{name} was removed.', { name: "Ming's old iCloud" }), { exact: true }),
    ).toBeVisible()
    await expect(accountRow(page, 'ming.old@example.com')).toHaveCount(0)
    await expect(accountRow(page, '@example.com')).toHaveCount(4)
  })

  test('has an empty state with the way to add one', async ({ page }) => {
    await open(page, '/settings/accounts', 'admin', 'no-accounts')
    await expect(page.getByRole('heading', { name: zhT('No iCloud accounts yet') })).toBeVisible()
    await expect(
      page
        .getByRole('main')
        .getByRole('link', { name: zhT('Add iCloud account') })
        .last(),
    ).toHaveAttribute('href', '/link?admin=1')
    await scan(page)
  })

  test('a user sees their own accounts there, not the table of all, nor by the API', async ({
    page,
  }) => {
    await open(page, '/settings/accounts', 'user')
    await expect(page.getByRole('region', { name: zhT('My iCloud accounts') })).toBeVisible()
    await expect(page.getByRole('table')).toHaveCount(0)
    await expect(page.getByText('meiling.chen@example.com')).toHaveCount(0)
    const status = await page.evaluate(
      async () => (await fetch('/api/v1/accounts?scope=manage')).status,
    )
    expect(status).toBe(403)
  })
})

test.describe('iCloud accounts list, dark', () => {
  test.use({ colorScheme: 'dark' })

  test('passes the accessibility scan', async ({ page }) => {
    await open(page, '/settings/accounts', 'super-admin')
    await expect(accountRow(page, '@example.com')).toHaveCount(5)
    await scan(page)
  })
})

test.describe('iCloud accounts in English', () => {
  test.use({ locale: 'en-US' })

  test('the list', async ({ page }) => {
    await listFlow(page, enT, 'en-US')
  })

  test('the account page', async ({ page }) => {
    await detailFlow(page, enT, 'en-US')
  })
})

for (const width of [1024, 768]) {
  test.describe(`iCloud accounts at ${width} px`, () => {
    test.use({ viewport: { width, height: 900 } })

    test('the list and an account never scroll sideways', async ({ page }) => {
      await open(page, '/settings/accounts', 'super-admin')
      await expect(accountRow(page, '@example.com')).toHaveCount(5)
      await expectNoHorizontalScroll(page)
      await open(page, '/settings/accounts/a_ming', 'super-admin', 'ming-syncing', 'held-deletions')
      await expect(page.getByRole('heading', { level: 1, name: "Ming's iCloud" })).toBeVisible()
      await expectNoHorizontalScroll(page)
    })
  })
}
