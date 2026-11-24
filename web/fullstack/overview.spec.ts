import type { ServerOptions } from './server'

import {
  accountId,
  callApi,
  createUserViaApi,
  expect,
  scan,
  seedAccounts,
  serverText,
  setUpServer,
  signOutViaApi,
  test,
  zhT,
} from './fixtures'

const hua = { name: "Hua's iCloud", appleId: 'hua.wang@example.com', folder: 'hua' }
const ming = { name: "Ming's iCloud", appleId: 'ming.wang@example.com', folder: 'ming' }

// Two accounts that need signing in (added from the command line, never signed in).
test.use({ serverOptions: { prepare: seedAccounts(hua, ming) } })

test('the overview: the summary, each backup, the vault, storage and activity', async ({
  page,
  server,
}) => {
  await setUpServer(page, server)
  await page.goto('/admin')
  await expect(page.getByRole('heading', { level: 1, name: zhT('Overview') })).toBeVisible()
  await expect(
    page.getByText(
      zhT('{count} iCloud accounts: {ok} OK, {syncing} syncing, {attention} need attention', {
        count: 2,
        ok: 0,
        syncing: 0,
        attention: 2,
      }),
    ),
  ).toBeVisible()

  // A card per account, and the way to all of them.
  const backups = page.getByRole('region', { name: zhT('iCloud account backups') })
  for (const account of [hua, ming]) {
    await expect(backups.getByRole('link', { name: new RegExp(account.name) })).toBeVisible()
  }

  // The vault and the storage of the allowed root.
  await expect(page.getByText(zhT('Freed in iCloud'))).toBeVisible()
  await expect(page.getByRole('heading', { name: zhT('Storage') })).toBeVisible()
  await expect(page.getByText(server.photos).first()).toBeVisible()

  // Activity: the start-up runs that found no Apple session.
  const activity = page.getByRole('region', { name: zhT('Recent activity') })
  for (const account of [hua, ming]) {
    await expect(
      activity.getByText(serverText('{account} failed to sync', { account: account.name })),
    ).toBeVisible()
  }
  await scan(page)

  // A card leads to its account.
  await backups
    .getByRole('link', { name: new RegExp(hua.name) })
    .first()
    .click()
  await expect(page.getByRole('heading', { level: 1, name: hua.name })).toBeVisible()
})

test('accounts that stopped before setup are listed under Needs attention too', async ({
  page,
  server,
}) => {
  test.fail(
    true,
    'the list shows only notifications that ask for action; accounts that stopped before any administrator existed have none, though GET /attention lists them',
  )
  await setUpServer(page, server)
  const attention = await callApi<{ accounts: { name: string; status: string }[] }>(
    page,
    'GET',
    '/attention',
  )
  expect(attention.body.accounts.map((a) => a.status)).toEqual(['needs_reauth', 'needs_reauth'])
  await page.goto('/admin')
  const region = page.getByRole('region', { name: zhT('Needs attention', {}, 'heading') })
  for (const account of [hua, ming]) {
    await expect(
      region.getByText(zhT('{account} needs sign-in', { account: account.name })),
    ).toBeVisible({ timeout: 5_000 })
  }
})

test.describe('an account that stops after setup', () => {
  const prepare: ServerOptions['prepare'] = (server) => {
    seedAccounts(hua)(server)
    server.command('account', 'configure', hua.name, '--scheduled', 'false')
  }
  test.use({ serverOptions: { prepare } })

  test('is listed under Needs attention, with the way to sign in again', async ({
    page,
    server,
  }) => {
    await setUpServer(page, server)
    const id = await accountId(page, hua.name)
    await page.goto('/admin')
    const attention = page.getByRole('region', { name: zhT('Needs attention', {}, 'heading') })
    await expect(attention).toContainText(zhT('Nothing needs attention. Backups run on schedule.'))
    // A sync finds no Apple session: the owner and administrators are told.
    expect((await callApi(page, 'POST', `/accounts/${id}/sync`)).status).toBe(202)
    await expect(
      attention.getByText(zhT('{account} needs sign-in', { account: hua.name })),
    ).toBeVisible()
    await scan(page)
  })
})

test('the overview is for administrators only, in the page and in the API', async ({
  page,
  server,
  api,
}) => {
  api.expect('403 GET /api/v1/storage', '403 GET /api/v1/activity')
  await setUpServer(page, server)
  const user = {
    username: 'hua',
    displayName: 'Hua Wang',
    role: 'user' as const,
    password: 'hua has a long password too',
  }
  await createUserViaApi(page, user)
  await signOutViaApi(page)
  await page.goto('/login')
  await page.getByLabel(zhT('User name')).fill(user.username)
  await page.getByLabel(zhT('Password'), { exact: true }).fill(user.password)
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
  await expect(page).not.toHaveURL(/\/login/)
  await page.goto('/admin')
  await expect(page.getByRole('heading', { level: 1 })).not.toHaveText(zhT('Overview'))
  for (const path of ['/storage', '/activity']) {
    expect((await callApi(page, 'GET', path)).status, path).toBe(403)
  }
  // The vault's figures are each user's own: none here.
  const summary = await callApi<{ accounts: unknown[] }>(page, 'GET', '/vault/summary')
  expect(summary.status).toBe(200)
  expect(summary.body.accounts).toEqual([])
})
