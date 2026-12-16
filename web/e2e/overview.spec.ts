import { expectHuaDownloading, huaSync } from './accounts-flows'
import { expect, open, scan, test, zhT } from './fixtures'

test.describe('administration overview', () => {
  test('shows what needs attention, each backup, the vault, storage and activity', async ({
    page,
  }) => {
    await open(page, '/settings/overview', 'super-admin')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Overview') })).toBeVisible()
    await expect(
      page.getByText(
        zhT('{count} iCloud accounts: {ok} OK, {syncing} syncing, {attention} need attention', {
          count: 5,
          ok: 1,
          syncing: 1,
          attention: 2,
        }),
      ),
    ).toBeVisible()
    const attention = page.getByRole('region', { name: zhT('Needs attention', {}, 'heading') })
    await expect(attention.getByRole('listitem')).toHaveCount(3)
    await expect(
      attention.getByText(zhT('{account} needs sign-in', { account: "Meiling's iCloud" })),
    ).toBeVisible()
    const backups = page.getByRole('region', { name: zhT('iCloud account backups') })
    await expect(backups.getByRole('link')).toHaveCount(6) // five rows and "All accounts"
    // Each row: the photos (the first sync's progress), the state and the last success.
    const hua = backups.getByRole('link', { name: /Hua's iCloud/ })
    await expectHuaDownloading(hua)
    await expect(hua).toContainText(zhT('First sync'))
    await expect(backups.getByRole('link', { name: /Ming's old iCloud/ })).toContainText(
      zhT('Disabled', {}, 'status'),
    )
    await expect(page.getByText(zhT('Freed in iCloud'))).toBeVisible()
    await expect(page.getByRole('heading', { name: zhT('Storage') })).toBeVisible()
    await expect(
      page.getByText(zhT('Only {size} left', { size: '2.1 GB' }), { exact: true }),
    ).toBeVisible()
    const activity = page.getByRole('region', { name: zhT('Recent activity') })
    await expect(activity.getByRole('listitem')).toHaveCount(4)
    await scan(page)
  })

  test('an account /attention lists without a notice is under Needs attention too', async ({
    page,
  }) => {
    await open(page, '/settings/overview', 'super-admin', 'reauth-unnoticed')
    const attention = page.getByRole('region', { name: zhT('Needs attention', {}, 'heading') })
    const item = attention
      .getByRole('listitem')
      .filter({ hasText: zhT('{account} needs sign-in', { account: "Meiling's iCloud" }) })
    await expect(item).toBeVisible()
    await item.getByRole('link', { name: zhT('View account') }).click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_meiling$/)
  })

  test('recent activity names people by their user names, as the server does', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'super-admin')
    await page.getByRole('tab', { name: zhT('Who can see it') }).click()
    await page
      .getByRole('button', { name: zhT('Add viewer') })
      .first()
      .click()
    const dialog = page.getByRole('dialog', { name: zhT('Add a viewer') })
    await dialog.getByRole('radio', { name: 'Qiang Wang' }).check()
    await dialog.getByRole('button', { name: zhT('Give access') }).click()
    await expect(dialog).toHaveCount(0)
    await page.goto('/settings/overview')
    const activity = page.getByRole('region', { name: zhT('Recent activity') })
    await expect(
      activity.getByText(
        zhT('{actor} made {target} a viewer of {account}', {
          actor: 'ming',
          target: 'qiang',
          account: "Ming's iCloud",
        }),
      ),
    ).toBeVisible()
  })

  test('the live progress of the first sync moves on its own', async ({ page }) => {
    await page.clock.install()
    await open(page, '/settings/overview', 'admin')
    const row = page.getByRole('link', { name: new RegExp("Hua's iCloud") })
    const done = await expectHuaDownloading(row)
    await page.clock.fastForward('02:00')
    await expect.poll(async () => (await huaSync(row)).done).toBeGreaterThan(done)
  })

  test('retrying a failed account starts a sync', async ({ page }) => {
    await open(page, '/settings/overview', 'admin')
    const failed = page
      .getByRole('region', { name: zhT('Needs attention', {}, 'heading') })
      .getByRole('listitem')
      .filter({ hasText: "Dad's iCloud" })
    await failed.getByRole('button', { name: zhT('Retry') }).click()
    await expect(page.getByText(zhT('Syncing again')).first()).toBeVisible()
  })

  test('the actions lead to the account and to network settings', async ({ page }) => {
    await open(page, '/settings/overview', 'admin')
    const attention = page.getByRole('region', { name: zhT('Needs attention', {}, 'heading') })
    await attention.getByRole('link', { name: zhT('Network and HTTPS') }).click()
    await expect(page).toHaveURL(/\/settings\/system\/network$/)
    await page.goBack()
    await page
      .getByRole('region', { name: zhT('iCloud account backups') })
      .getByRole('link', { name: new RegExp("Ming's iCloud") })
      .first()
      .click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_ming$/)
  })

  test('is for administrators only, in the page and in the API', async ({ page }) => {
    await open(page, '/settings/overview', 'user')
    await expect(page.getByRole('heading', { level: 1 })).not.toHaveText(zhT('Overview'))
    const status = await page.evaluate(async () =>
      Promise.all(
        ['/api/v1/storage', '/api/v1/activity'].map(async (u) => (await fetch(u)).status),
      ),
    )
    expect(status).toEqual([403, 403])
  })
})
