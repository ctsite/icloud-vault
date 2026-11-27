/**
 * The sync status in the top bar against the real server: "Sync now" with
 * its progress coming through the event stream, "Sync all", Apple asking to
 * slow down (a run stopped, "Retry" held until the server allows it), and a
 * viewer who sees the states only.
 */
import type { Page } from '@playwright/test'

import { openSyncStatus, syncButton, syncPanel, syncRow, textPattern } from '../e2e/sync-flows'

import {
  admin,
  callApi,
  createUserViaApi,
  expect,
  linkAccount,
  scan,
  setUpServer,
  signOutViaApi,
  test,
  zhT,
} from './fixtures'
import { startICloudProxy, type ICloudProxy } from './standins/icloud-proxy'

const tr = zhT

const syncTest = test.extend<{ icloudProxy: ICloudProxy }>({
  icloudProxy: async ({ icloud }, provide) => {
    const proxy = await startICloudProxy(icloud.env.ICV_TEST_ICLOUD_BASE)
    await provide(proxy)
    await proxy.stop()
  },
})

syncTest.use({
  icloudOptions: { items: 24, appleIds: ['ming@example.com', 'mom@example.com'] },
  serverOptions: async ({ icloud, icloudProxy }, provide) => {
    await provide({ env: { ...icloud.env, ICV_TEST_ICLOUD_BASE: icloudProxy.url } })
  },
})

async function signIn(page: Page, username: string, password: string) {
  await page.goto('/login')
  await page.getByLabel(tr('User name')).fill(username)
  await page.getByLabel(tr('Password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
  await expect(page).not.toHaveURL(/\/login/)
}

syncTest(
  'Sync now from the top bar, with the run followed through the event stream',
  async ({ page, server, icloud, icloudProxy: proxy }) => {
    await setUpServer(page, server)
    const ming = await linkAccount(page, server, icloud, {
      name: "Ming's iCloud",
      folder: 'ming',
      firstRun: 'none',
    })
    // Downloads held a little, so the run can be watched.
    proxy.delay('/dl/', 250)
    await page.goto('/')
    const panel = await openSyncStatus(page, tr)
    await scan(page)
    const row = syncRow(page, tr, ming.name)
    await expect(row.getByText(tr('Not synced yet'))).toBeVisible()
    await row.getByRole('button', { name: tr('Sync now') }).click()
    await expect(
      page.getByText(tr('{name} started syncing', { name: ming.name }), { exact: true }),
    ).toBeVisible()
    // The progress moves in place (only the stream says so while the panel is open).
    const photos = row.getByRole('progressbar', { name: tr('Photos') })
    await expect(photos).toBeVisible({ timeout: 30_000 })
    await expect(syncButton(page, tr).locator('svg[data-ring]')).toHaveCount(1)
    await expect
      .poll(async () => Number(await photos.getAttribute('aria-valuenow')), { timeout: 30_000 })
      .toBeGreaterThan(0)
    await expect(row.getByText(textPattern(tr, 'started {time} by you', ['time']))).toBeVisible()
    // It ends: the row is fine again, with "Sync now", and the ring is gone.
    await expect(row.getByRole('button', { name: tr('Sync now') })).toBeVisible({
      timeout: 60_000,
    })
    await expect(row.getByText(tr('OK', undefined, 'status'), { exact: true })).toBeVisible()
    await expect(syncButton(page, tr).locator('svg[data-ring]')).toHaveCount(0)
    await expect(panel).toBeVisible()
  },
)

syncTest('Sync all starts every account that can start', async ({ page, server, icloud }) => {
  await setUpServer(page, server)
  const ming = await linkAccount(page, server, icloud, {
    name: "Ming's iCloud",
    folder: 'ming',
    firstRun: 'none',
  })
  const mom = await linkAccount(page, server, icloud, {
    name: "Mom's iCloud",
    folder: 'mom',
    appleId: icloud.appleIds[1],
    firstRun: 'none',
  })
  await page.goto('/')
  const panel = await openSyncStatus(page, tr)
  await panel.getByRole('button', { name: tr('Sync all') }).click()
  await expect(
    page.getByText(tr('Started syncing {count} accounts', { count: 2 }), { exact: true }),
  ).toBeVisible()
  for (const account of [ming, mom]) {
    await expect
      .poll(
        async () =>
          (await callApi<{ lastSuccessAt: string | null }>(page, 'GET', `/accounts/${account.id}`))
            .body.lastSuccessAt,
        { timeout: 60_000 },
      )
      .not.toBeNull()
  }
  await expect(
    syncRow(page, tr, mom.name).getByRole('button', { name: tr('Sync now') }),
  ).toBeVisible({ timeout: 30_000 })
})

syncTest(
  'Apple asking to slow down stops the run; Retry waits as long as Apple asked',
  async ({ page, server, icloud, icloudProxy: proxy }) => {
    await setUpServer(page, server)
    const ming = await linkAccount(page, server, icloud, {
      name: "Ming's iCloud",
      folder: 'ming',
      firstRun: 'none',
    })
    await page.goto('/')
    await openSyncStatus(page, tr)
    const row = syncRow(page, tr, ming.name)
    // Apple slows down the check of the session and asks for ten minutes: the run stops.
    proxy.throttle('/validate', 1, 600)
    await row.getByRole('button', { name: tr('Sync now') }).click()
    await expect(
      row.getByText(
        tr('Apple asked to slow down, so this sync stopped. The next one tries again.'),
      ),
    ).toBeVisible({ timeout: 30_000 })
    await expect(row.getByText(tr('Error', undefined, 'status'), { exact: true })).toBeVisible()
    const retry = row.getByRole('button', { name: tr('Retry') })
    await expect(retry).toBeDisabled()
    await expect(
      row.getByText(textPattern(tr, 'You can retry after {time}.', ['time'])),
    ).toBeVisible()
    await expect(syncButton(page, tr)).toHaveAttribute('data-sync-alert', 'true')
    // The server holds manual syncs too, without asking Apple.
    const list = await callApi<{
      items: { id: string; syncWait: { until: string; fromApple: boolean } | null }[]
    }>(page, 'GET', '/accounts')
    const wait = list.body.items.find((a) => a.id === ming.id)?.syncWait
    expect(wait?.fromApple).toBe(true)
    const refused = await callApi<{ code: string; args: { retryAt: string } }>(
      page,
      'POST',
      `/accounts/${ming.id}/sync`,
    )
    expect([refused.status, refused.body.code]).toEqual([429, 'sync.too_soon'])
    expect(refused.body.args.retryAt).toBe(wait?.until)
    await scan(page)
    // A viewer of the account sees why, but no buttons.
    const hua = {
      username: 'hua',
      displayName: 'Hua Wang',
      role: 'user' as const,
      password: 'another long sentence of words',
    }
    await createUserViaApi(page, hua)
    const users = await callApi<{ items: { id: string; username: string }[] }>(
      page,
      'GET',
      '/users',
    )
    const huaId = users.body.items.find((u) => u.username === 'hua')?.id ?? ''
    expect((await callApi(page, 'PUT', `/accounts/${ming.id}/viewers/${huaId}`)).status).toBe(200)
    await signOutViaApi(page)
    await signIn(page, hua.username, hua.password)
    const panel = await openSyncStatus(page, tr)
    const seen = syncRow(page, tr, ming.name)
    await expect(seen.getByText(tr('Viewer'), { exact: true })).toBeVisible()
    await expect(seen.getByRole('button')).toHaveCount(0)
    await expect(panel.getByRole('button', { name: tr('Sync all') })).toHaveCount(0)
    await expect(
      panel.getByText(tr("You're a viewer: only owners and administrators can start a sync")),
    ).toBeVisible()
    const forbidden = await callApi(page, 'POST', `/accounts/${ming.id}/sync`)
    expect(forbidden.status).toBe(403)
    await signOutViaApi(page)
    await signIn(page, admin.username, admin.password)
    await expect(syncButton(page, tr)).toBeVisible()
    await expect(syncPanel(page, tr)).toHaveCount(0)
  },
)
