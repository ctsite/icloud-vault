import { expect, open, openAvatarMenu, test, zhT } from './fixtures'

const adminLinks: [string, string?][] = [
  ['Overview'],
  ['iCloud accounts'],
  ['Users and access'],
  ['Integrations'],
  ['System', 'settings'],
  ['Audit log'],
  ['About and updates'],
]

const mainLinks = ['Albums', 'Photos'] as const

test.describe('navigation by role', () => {
  test('a user sees no administration and cannot open it by address', async ({ page }) => {
    await open(page, '/settings/accounts', 'user')
    const list = page.getByRole('navigation', { name: zhT('Settings') })
    await expect(list.getByRole('link', { name: zhT('iCloud accounts') })).toHaveAttribute(
      'aria-current',
      'page',
    )
    await expect(list.getByText(zhT('Administration'), { exact: true })).toHaveCount(0)
    await openAvatarMenu(page, zhT)
    await expect(
      page
        .getByRole('dialog', { name: zhT('Settings and account') })
        .getByText(new RegExp(zhT('User', {}, 'role')))
        .first(),
    ).toBeVisible()
    await page.goto('/settings/users')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Only administrators can see this page') }),
    ).toBeVisible()
  })

  test('an administrator sees every administration page, with badges', async ({ page }) => {
    await open(page, '/settings', 'admin')
    const admin = page.getByRole('navigation', { name: zhT('Settings and administration') })
    for (const [key, context] of adminLinks) {
      await expect(
        admin.getByRole('link', { name: new RegExp(`^${zhT(key, {}, context)}`) }),
      ).toBeVisible()
    }
    await expect(
      admin.getByRole('link', {
        name: new RegExp(
          `^${zhT('iCloud accounts')}.*${zhT('{count} need attention', { count: 2 })}`,
        ),
      }),
    ).toBeVisible()
    for (const [key, context] of adminLinks) {
      await admin.getByRole('link', { name: new RegExp(`^${zhT(key, {}, context)}`) }).click()
      await expect(
        page.getByRole('heading', { level: 1, name: zhT(key, {}, context) }),
      ).toBeVisible()
    }
  })

  test('the super administrator sees all accounts and is not warned about themselves', async ({
    page,
  }) => {
    await open(page, '/settings/accounts', 'super-admin')
    await openAvatarMenu(page, zhT)
    await expect(
      page
        .getByRole('dialog', { name: zhT('Settings and account') })
        .getByText(new RegExp(zhT('Super administrator')))
        .first(),
    ).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(
      page.getByRole('navigation', { name: zhT('Settings and administration') }),
    ).toBeVisible()
    await expect(
      page.getByText(
        zhT("The super administrator, {name}, can see this account's photos.", {
          name: 'Ming Wang',
        }),
      ),
    ).toHaveCount(0)
  })

  test('a user is told the super administrator can see their account', async ({ page }) => {
    await open(page, '/settings/accounts', 'user')
    await expect(
      page
        .getByText(
          zhT("The super administrator, {name}, can see this account's photos.", {
            name: 'Ming Wang',
          }),
        )
        .first(),
    ).toBeVisible()
  })

  test('every navigation entry leads to a titled page', async ({ page }) => {
    await open(page, '/', 'user')
    const nav = page.getByRole('navigation', { name: zhT('Main') })
    for (const name of mainLinks) {
      await nav.getByRole('link', { name: zhT(name) }).click()
      await expect(page).toHaveTitle(zhT('{page} · Vault for iCloud', { page: zhT(name) }))
    }
    await page.goto('/no/such/page')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Page not found') })).toBeVisible()
  })

  test('the notification centre lists, filters and marks notifications', async ({ page }) => {
    await open(page, '/', 'admin')
    const bell = page.getByRole('button', {
      name: zhT('Notifications, {count} need attention', { count: 3 }),
    })
    await bell.click()
    const panel = page.getByRole('dialog', { name: zhT('Notifications') })
    await expect(panel.getByRole('listitem')).toHaveCount(5)
    await panel
      .getByRole('radio', { name: new RegExp(zhT('Needs attention', {}, 'filter')) })
      .click()
    await expect(panel.getByRole('listitem')).toHaveCount(3)
    await expect(panel.getByText(zhT('Unread'))).toHaveCount(3)
    await panel.getByRole('button', { name: zhT('Mark all as read') }).click()
    await expect(panel.getByText(zhT('Unread'))).toHaveCount(0)
    await panel.getByRole('button', { name: zhT('Network and HTTPS') }).click()
    await expect(panel).toBeHidden()
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('System', {}, 'settings') }),
    ).toBeVisible()
  })
})
