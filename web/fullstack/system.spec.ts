import { mkdirSync, mkdtempSync, realpathSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import type { Page } from '@playwright/test'

import { contentSecurityPolicy } from '../csp'

import {
  callApi,
  expect,
  scan,
  seedAccounts,
  serverText,
  setUpServer,
  test,
  totpCode,
  zhT,
} from './fixtures'

test('system settings, the required second step, and the audit filters on the real server', async ({
  page,
  server,
  api,
}) => {
  test.setTimeout(120_000)
  // Requiring two-step verification restricts this administrator at once.
  api.expect('403 GET /api/v1/settings/security auth.totp_enrollment_required')
  await setUpServer(page, server)

  // General: the server's own settings save.
  await page.goto('/settings/system/general')
  const name = page.getByRole('textbox', { name: zhT('Name') })
  await expect(name).toBeVisible()
  await name.fill('Family photos')
  await page.getByRole('button', { name: zhT('Save') }).click()
  await expect(page.getByText(zhT('Saved'), { exact: true }).first()).toBeVisible()
  await scan(page)

  // Sign-in and security: requiring two-step verification sends this administrator to set it up.
  await page.goto('/settings/system/security')
  await page
    .getByRole('switch', { name: zhT('Require two-step verification for everyone') })
    .click()
  await page.getByRole('button', { name: zhT('Require it') }).click()
  await expect(page).toHaveURL(/\/required/)
  await expect(
    page.getByRole('heading', { name: zhT('Set up two-step verification') }),
  ).toBeVisible()
  const secret = (await page.locator('code').first().textContent()) ?? ''
  await page.getByLabel(zhT('Digit {n}', { n: 1 })).click()
  await page.keyboard.type(totpCode(secret))
  await expect(page.getByRole('heading', { name: zhT('Save your recovery codes') })).toBeVisible()

  // The audit log's filters, which are partly additions to the server's query.
  await page.goto('/settings/audit')
  await expect(page.getByRole('heading', { level: 1, name: zhT('Audit log') })).toBeVisible()
  await page.getByRole('button', { name: zhT('Sign-ins'), exact: true }).click()
  await page.getByRole('combobox', { name: zhT('When') }).click()
  await page.getByRole('option', { name: zhT('Last 24 hours'), exact: true }).click()
  await expect(page.locator('main')).not.toContainText(zhT("Couldn't load this"))
})

test("the server sends the website's security headers", async ({ page }) => {
  for (const path of ['/', '/settings/overview', '/api/v1/session']) {
    const response = await page.request.get(path)
    const headers = response.headers()
    expect(headers['content-security-policy'], path).toBe(contentSecurityPolicy)
    expect(headers['x-content-type-options'], path).toBe('nosniff')
    expect(headers['referrer-policy'], path).toBe('same-origin')
    expect(headers['strict-transport-security'], path).toBeUndefined()
  }
})

test.describe('backup folders', () => {
  test.use({
    serverOptions: {
      prepare: seedAccounts({
        name: "Hua's iCloud",
        appleId: 'hua.wang@example.com',
        folder: 'hua',
      }),
    },
  })

  test('adding an allowed folder, refusing a system one, and not removing one in use', async ({
    page,
    server,
    api,
  }) => {
    api.expect(
      '422 POST /api/v1/settings/roots validation.failed path=root.system',
      '409 DELETE /api/v1/settings/roots?path=',
    )
    await setUpServer(page, server)
    // Outside the data folder: the server refuses its own folders.
    const more = realpathSync(mkdtempSync(join(tmpdir(), 'icv-fullstack-root-')))
    const inside = join(server.dataDir, 'more-photos')
    mkdirSync(inside)
    await page.goto('/settings/system/storage')
    await expect(page.getByText(server.photos, { exact: true })).toBeVisible()
    await scan(page)

    // A system folder is refused, with the reason on the field.
    const input = page.getByRole('textbox', { name: zhT('Folder in the container') })
    await input.fill('/etc/backups')
    await page.getByRole('button', { name: zhT('Add', {}, 'root') }).click()
    await expect(
      page.getByText(
        serverText('{path} is a system folder; backups cannot go there.', {
          path: '/etc/backups',
        }),
      ),
    ).toBeVisible()
    await expect(input).toHaveAttribute('aria-invalid', 'true')
    // So is one inside the service's own data folder.
    await input.fill(inside)
    await page.getByRole('button', { name: zhT('Add', {}, 'root') }).click()
    await expect(
      page.getByText(
        serverText('{path} is a system folder; backups cannot go there.', { path: inside }),
      ),
    ).toBeVisible()

    // Another folder is added, and kept by the server.
    await input.fill(more)
    await page.getByRole('button', { name: zhT('Add', {}, 'root') }).click()
    await expect(page.getByText(more, { exact: true })).toBeVisible()
    await expect(input).toHaveValue('')
    const roots = await callApi<{ items: { path: string }[] }>(page, 'GET', '/settings/roots')
    expect(roots.body.items.map((r) => r.path)).toEqual([server.photos, more])

    // The folder an account uses cannot be removed; it says which account.
    await page.getByRole('button', { name: zhT('Remove {path}', { path: server.photos }) }).click()
    const blocked = page.getByRole('dialog', {
      name: zhT("{path} can't be removed yet", { path: server.photos }),
    })
    await expect(blocked.getByRole('link', { name: "Hua's iCloud" })).toBeVisible()
    await scan(page)
    await blocked
      .getByRole('button', { name: zhT('Close') })
      .first()
      .click()

    // The unused one goes.
    await page.getByRole('button', { name: zhT('Remove {path}', { path: more }) }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Remove') })
      .click()
    await expect(page.getByText(more, { exact: true })).toHaveCount(0)
    const after = await callApi<{ items: { path: string }[] }>(page, 'GET', '/settings/roots')
    expect(after.body.items.map((r) => r.path)).toEqual([server.photos])
    rmSync(more, { recursive: true, force: true })
  })
})

interface Channel {
  id: string
  name: string
  enabled: boolean
  settings: { kind: string; serverUrl: string; topic: string; tokenSet: boolean }
  lastDelivery: { ok: boolean } | null
}

async function channels(page: Page): Promise<Channel[]> {
  return (await callApi<{ items: Channel[] }>(page, 'GET', '/settings/notification-channels')).body
    .items
}

test('an ntfy channel: added, tested (sent and refused), changed and removed', async ({
  page,
  server,
  ntfy,
}) => {
  await setUpServer(page, server)
  await page.goto('/settings/system/notifications')
  await page
    .getByRole('button', { name: zhT('Add a channel') })
    .first()
    .click()
  const dialog = page.getByRole('dialog', { name: zhT('Add a channel') })
  await dialog.getByRole('textbox', { name: zhT('Name') }).fill('Family phones')
  await dialog.getByRole('textbox', { name: zhT('Server address') }).fill(ntfy.url)
  await dialog.getByRole('textbox', { name: zhT('Topic') }).fill('family-photos-7Kq2')
  await dialog.getByLabel(zhT('Access token (optional)')).fill('tk_standin_token')
  await scan(page)
  await dialog.getByRole('button', { name: zhT('Add', {}, 'channel') }).click()
  await expect(dialog).toHaveCount(0)
  const row = page.getByRole('listitem').filter({ hasText: 'Family phones' })
  await expect(row).toBeVisible()
  const [created] = await channels(page)
  expect(created?.settings).toEqual({
    kind: 'ntfy',
    serverUrl: ntfy.url,
    topic: 'family-photos-7Kq2',
    tokenSet: true,
  })

  // A test message reaches the ntfy server, with the token.
  await row.getByRole('button', { name: zhT('Send a test') }).click()
  await expect(page.getByText(zhT('Test message sent')).first()).toBeVisible()
  const [message] = ntfy.messages()
  expect(message?.topic).toBe('family-photos-7Kq2')
  expect(message?.authorization).toBe('Bearer tk_standin_token')
  expect(message?.title).not.toBe('')
  await expect(row).toContainText(zhT('Last sent {when}', { when: '' }).trim())

  // The server refuses the next one: the test says so, and so does the row.
  ntfy.answerWith(500)
  const answer = page.waitForResponse('**/api/v1/settings/notification-channels/*/test')
  await row.getByRole('button', { name: zhT('Send a test') }).click()
  expect(await (await answer).json()).toMatchObject({ ok: false })
  await expect(row).toContainText(
    serverText('The test message could not be sent. See the details.'),
  )
  expect((await channels(page))[0]?.lastDelivery?.ok).toBe(false)
  await scan(page)
  ntfy.answerWith(200)

  // Changed: another topic; the token stays without being shown.
  await row.getByRole('button', { name: zhT('Edit') }).click()
  const edit = page.getByRole('dialog', { name: zhT('Edit {name}', { name: 'Family phones' }) })
  await edit.getByRole('textbox', { name: zhT('Topic') }).fill('family-photos-9Zx4')
  await edit.getByRole('button', { name: zhT('Save') }).click()
  await expect(page.getByText(zhT('Channel saved')).first()).toBeVisible()
  expect((await channels(page))[0]?.settings).toMatchObject({
    topic: 'family-photos-9Zx4',
    tokenSet: true,
  })

  // Turned off, then removed.
  await row.getByRole('switch').click()
  await expect(row).toContainText(
    zhT("Off: hidden in everyone's notification settings, nobody receives it"),
  )
  expect((await channels(page))[0]?.enabled).toBe(false)
  await row.getByRole('button', { name: zhT('Remove') }).click()
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: zhT('Remove') })
    .click()
  await expect(page.getByText('Family phones')).toHaveCount(0)
  expect(await channels(page)).toEqual([])
})

test('the kinds of channel offered are the ones the server can send through', async ({
  page,
  server,
}) => {
  test.fail(
    true,
    'the website offers five kinds (email, Telegram, Discord and webhook too); the server has only ntfy (channel.kind_unsupported)',
  )
  await setUpServer(page, server)
  await page.goto('/settings/system/notifications')
  await page
    .getByRole('button', { name: zhT('Add a channel') })
    .first()
    .click()
  const dialog = page.getByRole('dialog', { name: zhT('Add a channel') })
  await dialog.getByRole('combobox', { name: zhT('Kind') }).click()
  await expect(page.getByRole('option')).toHaveCount(1, { timeout: 3_000 })
})
