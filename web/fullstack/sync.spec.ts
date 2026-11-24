import type { Page } from '@playwright/test'

import type { ServerOptions } from './server'

import {
  accountId,
  admin,
  callApi,
  expect,
  scan,
  seedAccounts,
  setUpServer,
  test,
  zhT,
} from './fixtures'

const hua = { name: "Hua's iCloud", appleId: 'hua.wang@example.com', folder: 'hua' }

function currentSync(page: Page) {
  return page.getByRole('region', { name: zhT('Current sync'), exact: true }).first()
}

/** The sync controls when nothing runs: each refused with `sync.not_running`. */
async function nothingToControl(page: Page, id: string) {
  for (const action of ['pause', 'resume', 'cancel']) {
    const answer = await callApi<{ code: string }>(page, 'POST', `/accounts/${id}/sync/${action}`)
    expect([answer.status, answer.body.code], action).toEqual([409, 'sync.not_running'])
  }
}

test.describe('an account never signed in to Apple, not on a schedule', () => {
  // Off the schedule, so no run at start-up finds it without a session first.
  const prepare: ServerOptions['prepare'] = (server) => {
    seedAccounts(hua)(server)
    server.command('account', 'configure', hua.name, '--scheduled', 'false')
  }
  test.use({ serverOptions: { prepare } })

  test('Sync now finds no Apple session: the account then needs signing in, and nothing runs', async ({
    page,
    server,
  }) => {
    await setUpServer(page, server)
    const id = await accountId(page, hua.name)
    await page.goto(`/admin/accounts/${id}`)
    await expect(page.getByRole('heading', { level: 1, name: hua.name })).toBeVisible()
    await expect(page.getByText(zhT('Waiting for first sync')).first()).toBeVisible()
    await expect(currentSync(page)).toContainText(zhT('No sync is running, and none is scheduled.'))
    await scan(page)
    const started = page.waitForResponse(
      (r) => r.url().endsWith(`/api/v1/accounts/${id}/sync`) && r.request().method() === 'POST',
    )
    await currentSync(page)
      .getByRole('button', { name: zhT('Sync now') })
      .click()
    expect((await started).status()).toBe(202)
    // The run stops at once without a session; the page follows by itself.
    await expect(currentSync(page)).toContainText(
      zhT("Syncing waits until Apple's sign-in is renewed."),
    )
    await expect(
      page.getByRole('link', { name: zhT('Sign in again'), exact: true }).first(),
    ).toHaveAttribute('href', `/accounts/${id}/verify`)
    const runs = await callApi<{ items: { cause: string; status: string }[] }>(
      page,
      'GET',
      `/accounts/${id}/runs`,
    )
    expect(runs.body.items.map((r) => [r.cause, r.status])).toEqual([['manual', 'failed']])
    await nothingToControl(page, id)
  })

  test('the failed run says why, with the date and the owner', async ({ page, server }) => {
    test.fail(
      true,
      'the server fills the run error\'s expiredAt and owner with "?" (GET /accounts/{id}/runs)',
    )
    await setUpServer(page, server)
    const id = await accountId(page, hua.name)
    expect((await callApi(page, 'POST', `/accounts/${id}/sync`)).status).toBe(202)
    await expect
      .poll(
        async () => (await callApi<{ status: string }>(page, 'GET', `/accounts/${id}`)).body.status,
      )
      .toBe('needs_reauth')
    const runs = await callApi<{
      items: { cause: string; error: { code: string; args: Record<string, string> } | null }[]
    }>(page, 'GET', `/accounts/${id}/runs`)
    const error = runs.body.items[0]?.error
    expect(error?.code).toBe('account.session_expired')
    // The account itself says it with both filled in.
    const detail = await callApi<{ statusDetail: { args: Record<string, string> } }>(
      page,
      'GET',
      `/accounts/${id}`,
    )
    expect(detail.body.statusDetail.args.owner).toBe(admin.displayName)
    expect(error?.args.owner).toBe(admin.displayName)
    expect(error?.args.expiredAt).not.toBe('?')
  })
})

test.describe('an account that needs signing in', () => {
  test.use({ serverOptions: { prepare: seedAccounts(hua) } })

  test('it does not sync, nor when turned off, and the page says why', async ({ page, server }) => {
    await setUpServer(page, server)
    const id = await accountId(page, hua.name)
    await page.goto(`/admin/accounts/${id}`)
    await expect(currentSync(page)).toContainText(
      zhT("Syncing waits until Apple's sign-in is renewed."),
    )
    await expect(currentSync(page).getByRole('button', { name: zhT('Sync now') })).toHaveCount(0)
    const refused = await callApi<{ code: string }>(page, 'POST', `/accounts/${id}/sync`)
    expect([refused.status, refused.body.code]).toEqual([409, 'account.needs_reauth'])
    await nothingToControl(page, id)

    // Turned off: nothing syncs, and it says so; then on again.
    await page.getByRole('button', { name: zhT('More actions') }).click()
    await page.getByRole('menuitem', { name: zhT('Turn off…') }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Turn off') })
      .click()
    await expect(page.getByText(zhT('This account is turned off'), { exact: true })).toBeVisible()
    await expect(currentSync(page)).toContainText(
      zhT('Nothing syncs while the account is turned off.'),
    )
    const off = await callApi<{ code: string }>(page, 'POST', `/accounts/${id}/sync`)
    expect([off.status, off.body.code]).toEqual([409, 'account.disabled'])
    await scan(page)
    await page
      .getByRole('main')
      .getByRole('button', { name: zhT('Turn on') })
      .first()
      .click()
    await expect(
      page.getByText(zhT('{name} is turned on.', { name: hua.name }), { exact: true }),
    ).toBeVisible()
    await expect(currentSync(page)).toContainText(
      zhT("Syncing waits until Apple's sign-in is renewed."),
    )
  })

  test('a change reaches another open page over the event stream', async ({
    page,
    server,
    context,
  }) => {
    await setUpServer(page, server)
    const id = await accountId(page, hua.name)
    // Another tab of the same administrator shows the list.
    const other = await context.newPage()
    const stream = other.waitForResponse((r) => r.url().includes('/api/v1/events'))
    await other.goto('/admin/accounts')
    expect((await stream).status()).toBe(200)
    await expect(other.getByText(hua.name).first()).toBeVisible()

    // This tab renames it; the other follows without a reload.
    await page.goto(`/admin/accounts/${id}`)
    await page.getByRole('tab', { name: zhT('Settings') }).click()
    await page.getByRole('textbox', { name: zhT('Name') }).fill('Family photos')
    await page
      .getByRole('button', { name: zhT('Save') })
      .first()
      .click()
    await expect(page.getByRole('heading', { level: 1, name: 'Family photos' })).toBeVisible()
    await expect(other.getByText('Family photos').first()).toBeVisible()
    await expect(other.getByText(hua.name)).toHaveCount(0)
    await other.close()
  })
})
