import { expect, open, test, zhT } from './fixtures'

const adminLinks = [
  'Overview',
  'iCloud accounts',
  'Users and access',
  'Integrations',
  'System settings',
  'Audit log',
  'About and updates',
] as const

const mainLinks: Record<string, string> = {
  albums: 'Albums',
  search: 'Search',
  me: 'Me',
  photos: 'Photos',
}

test.describe('navigation by role', () => {
  test('a user sees no administration and cannot open it by address', async ({ page }) => {
    await open(page, '/', 'user')
    const sidebar = page.getByRole('complementary')
    await expect(sidebar.getByRole('link', { name: zhT('Photos') })).toHaveAttribute(
      'aria-current',
      'page',
    )
    await expect(sidebar.getByText(zhT('Administration'), { exact: true })).toHaveCount(0)
    await expect(sidebar.getByText(zhT('User', {}, 'role'), { exact: true })).toBeVisible()
    await page.goto('/admin/users')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Only administrators can see this page') }),
    ).toBeVisible()
  })

  test('an administrator sees every administration page, with badges', async ({ page }) => {
    await open(page, '/', 'admin')
    const admin = page.getByRole('navigation', { name: zhT('Administration') })
    for (const key of adminLinks) {
      await expect(admin.getByRole('link', { name: new RegExp(zhT(key)) })).toBeVisible()
    }
    await expect(
      admin.getByRole('link', {
        name: new RegExp(zhT('{count} need attention', { count: 2 })),
      }),
    ).toBeVisible()
    await expect(
      page.getByRole('complementary').getByText(zhT('Administrator'), { exact: true }),
    ).toBeVisible()
    // Pages that are built have their own tests.
    const built = new Set<string>(['Users and access', 'Integrations', 'Audit log'])
    for (const key of adminLinks) {
      await admin.getByRole('link', { name: new RegExp(zhT(key)) }).click()
      await expect(page.getByRole('heading', { level: 1, name: zhT(key) })).toBeVisible()
    }
  })

  test('the super administrator sees all accounts and is not warned about themselves', async ({
    page,
  }) => {
    await open(page, '/me', 'super-admin')
    await expect(
      page.getByRole('complementary').getByText(zhT('Super administrator'), { exact: true }),
    ).toBeVisible()
    await expect(page.getByRole('navigation', { name: zhT('Administration') })).toBeVisible()
    await expect(page.getByText(zhT('Super administrator'), { exact: true }).first()).toBeVisible()
    await expect(
      page.getByText(
        zhT("The super administrator, {name}, can see this account's photos.", {
          name: 'Ming Wang',
        }),
      ),
    ).toHaveCount(0)
  })

  test('an administrator is told the super administrator can see their account', async ({
    page,
  }) => {
    await open(page, '/me', 'admin')
    await expect(
      page.getByText(
        zhT("The super administrator, {name}, can see this account's photos.", {
          name: 'Ming Wang',
        }),
      ),
    ).toBeVisible()
  })

  test('every navigation entry leads to a titled page', async ({ page }) => {
    await open(page, '/', 'user')
    for (const name of Object.values(mainLinks)) {
      await page
        .getByRole('complementary')
        .getByRole('link', { name: zhT(name) })
        .click()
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
      page.getByRole('heading', { level: 1, name: zhT('System settings') }),
    ).toBeVisible()
  })
})
