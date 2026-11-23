import { expect, open, test, zhT } from './fixtures'

const adminLinks = [
  'overview',
  'accounts',
  'users',
  'integrations',
  'system',
  'audit',
  'about',
] as const

test.describe('navigation by role', () => {
  test('a user sees no administration and cannot open it by address', async ({ page }) => {
    await open(page, '/', 'user')
    const sidebar = page.getByRole('complementary')
    await expect(sidebar.getByRole('link', { name: zhT('nav.photos') })).toHaveAttribute(
      'aria-current',
      'page',
    )
    await expect(sidebar.getByText(zhT('nav.admin'), { exact: true })).toHaveCount(0)
    await expect(sidebar.getByText(zhT('role.user'), { exact: true })).toBeVisible()
    await page.goto('/admin/users')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('forbidden.title') }),
    ).toBeVisible()
  })

  test('an administrator sees every administration page, with badges', async ({ page }) => {
    await open(page, '/', 'admin')
    const admin = page.getByRole('navigation', { name: zhT('nav.admin') })
    for (const key of adminLinks) {
      await expect(admin.getByRole('link', { name: new RegExp(zhT(`nav.${key}`)) })).toBeVisible()
    }
    await expect(
      admin.getByRole('link', {
        name: new RegExp(zhT('nav.accountsNeedAction_other', { count: 2 })),
      }),
    ).toBeVisible()
    await expect(
      page.getByRole('complementary').getByText(zhT('role.admin'), { exact: true }),
    ).toBeVisible()
    for (const key of adminLinks) {
      await admin.getByRole('link', { name: new RegExp(zhT(`nav.${key}`)) }).click()
      await expect(page.getByRole('heading', { level: 1, name: zhT(`nav.${key}`) })).toBeVisible()
      await expect(page.getByRole('heading', { name: zhT('placeholder.title') })).toBeVisible()
    }
  })

  test('the super administrator sees all accounts and is not warned about themselves', async ({
    page,
  }) => {
    await open(page, '/me', 'super-admin')
    await expect(
      page.getByRole('complementary').getByText(zhT('role.super_admin'), { exact: true }),
    ).toBeVisible()
    await expect(page.getByRole('navigation', { name: zhT('nav.admin') })).toBeVisible()
    await expect(page.getByText(zhT('me.shared.all'), { exact: true }).first()).toBeVisible()
    await expect(
      page.getByText(zhT('me.accounts.superAdminSees', { name: 'Ming Wang' })),
    ).toHaveCount(0)
  })

  test('an administrator is told the super administrator can see their account', async ({
    page,
  }) => {
    await open(page, '/me', 'admin')
    await expect(
      page.getByText(zhT('me.accounts.superAdminSees', { name: 'Ming Wang' })),
    ).toBeVisible()
  })

  test('every navigation entry leads to a titled page', async ({ page }) => {
    await open(page, '/', 'user')
    for (const key of ['albums', 'search', 'me', 'photos'] as const) {
      await page
        .getByRole('complementary')
        .getByRole('link', { name: zhT(`nav.${key}`) })
        .click()
      await expect(page).toHaveTitle(`${zhT(`nav.${key}`)} · Vault for iCloud`)
    }
    await page.goto('/no/such/page')
    await expect(page.getByRole('heading', { level: 1, name: zhT('notFound.title') })).toBeVisible()
  })

  test('the notification centre lists, filters and marks notifications', async ({ page }) => {
    await open(page, '/', 'admin')
    const bell = page.getByRole('button', { name: zhT('shell.bellWithCount_other', { count: 3 }) })
    await bell.click()
    const panel = page.getByRole('dialog', { name: zhT('notifications.title') })
    await expect(panel.getByRole('listitem')).toHaveCount(5)
    await panel.getByRole('radio', { name: new RegExp(zhT('notifications.needsAction')) }).click()
    await expect(panel.getByRole('listitem')).toHaveCount(3)
    await expect(panel.getByText(zhT('notifications.unread'))).toHaveCount(3)
    await panel.getByRole('button', { name: zhT('notifications.markAllRead') }).click()
    await expect(panel.getByText(zhT('notifications.unread'))).toHaveCount(0)
    await panel.getByRole('button', { name: zhT('notifications.action.network') }).click()
    await expect(panel).toBeHidden()
    await expect(page.getByRole('heading', { level: 1, name: zhT('nav.system') })).toBeVisible()
  })
})
