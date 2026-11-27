import { mkdirSync, mkdtempSync, realpathSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import type { Page } from '@playwright/test'

import { contentSecurityPolicy } from '../csp'

import {
  admin,
  callApi,
  expect,
  scan,
  seedAccounts,
  serverText,
  setUpServer,
  signOutViaApi,
  test,
  totpCode,
  zhT,
} from './fixtures'

/**
 * Does what makes the audit page ask the server for a new list, and waits
 * for the answer whose query `matches`: it must succeed. Returns its
 * entries' actions.
 */
async function auditActions(
  page: Page,
  matches: (query: URLSearchParams) => boolean,
  act: () => Promise<void>,
): Promise<string[]> {
  const answer = page.waitForResponse((response) => {
    const url = new URL(response.url())
    return url.pathname === '/api/v1/audit' && matches(url.searchParams)
  })
  await act()
  const response = await answer
  expect(response.status(), `${response.url()}: ${await response.text()}`).toBe(200)
  const body = (await response.json()) as { items: { action: string }[] }
  return body.items.map((entry) => entry.action)
}

test('system settings, the required second step, and the audit filters on the real server', async ({
  page,
  server,
  api,
}) => {
  test.setTimeout(120_000)
  // Requiring two-step verification restricts this administrator at once.
  api.expect('403 GET /api/v1/settings/security auth.totp_enrollment_required')
  await setUpServer(page, server)
  // A sign-in of its own for the audit log (the setup signs in without writing one).
  await signOutViaApi(page)
  const signedIn = await callApi(page, 'POST', '/session', {
    username: admin.username,
    password: admin.password,
  })
  expect(signedIn.status).toBe(200)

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

  // The audit log's filters: each kind and time as the server answers it.
  await page.goto('/settings/audit')
  await expect(page.getByRole('heading', { level: 1, name: zhT('Audit log') })).toBeVisible()
  const kinds = page.getByRole('group', { name: zhT('Kind of action') })
  const signIn = page
    .getByRole('main')
    .getByText(serverText('{actor} signed in.', { actor: admin.displayName }), { exact: true })
  const setUp = page.getByRole('main').getByText(
    serverText('First-run setup made {target} the super administrator.', {
      target: admin.displayName,
    }),
    { exact: true },
  )
  await expect(setUp).toBeVisible()
  const signIns = await auditActions(
    page,
    (query) => query.get('action') === 'auth.*' && !query.has('since'),
    () => kinds.getByRole('button', { name: zhT('Sign-ins'), exact: true }).click(),
  )
  expect(signIns).toContain('auth.sign_in')
  expect(signIns.filter((action) => !action.startsWith('auth.'))).toEqual([])
  await expect(signIn).toBeVisible()
  await expect(setUp).toHaveCount(0)

  const lastDay = await auditActions(
    page,
    (query) => {
      const since = Date.parse(query.get('since') ?? '')
      const day = 24 * 3600_000
      return query.get('action') === 'auth.*' && Math.abs(Date.now() - since - day) < 3600_000
    },
    async () => {
      await page.getByRole('combobox', { name: zhT('When') }).click()
      await page.getByRole('option', { name: zhT('Last 24 hours'), exact: true }).click()
    },
  )
  expect(lastDay).toEqual(signIns)
  await expect(signIn).toBeVisible()

  // A kind of several groups.
  const users = await auditActions(
    page,
    (query) => query.get('action') === 'user.*,setup.*' && query.has('since'),
    () => kinds.getByRole('button', { name: zhT('Users'), exact: true }).click(),
  )
  expect(users).toContain('setup.complete')
  expect(users.filter((action) => !/^(user|setup)\./.test(action))).toEqual([])
  await expect(setUp).toBeVisible()
  await expect(signIn).toHaveCount(0)
  await expect(
    page.getByRole('heading', { name: zhT("The audit log couldn't be loaded") }),
  ).toHaveCount(0)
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
    await expect(page.getByText(server.backups, { exact: true })).toBeVisible()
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
    expect(roots.body.items.map((r) => r.path)).toEqual([server.backups, more])

    // The folder an account uses cannot be removed; it says which account.
    await page.getByRole('button', { name: zhT('Remove {path}', { path: server.backups }) }).click()
    const blocked = page.getByRole('dialog', {
      name: zhT("{path} can't be removed yet", { path: server.backups }),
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
    expect(after.body.items.map((r) => r.path)).toEqual([server.backups])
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

  // The details: both tests in the channel's deliveries, newest first, the refusal with its reason.
  await row.getByRole('button', { name: zhT('Deliveries') }).click()
  const log = page.getByRole('dialog', {
    name: zhT('Deliveries through {name}', { name: 'Family phones' }),
  })
  const rows = log.locator('tbody tr')
  await expect(rows).toHaveCount(2)
  await expect(rows.nth(0)).toContainText(zhT('Failed', {}, 'delivery'))
  await expect(rows.nth(0)).toContainText('500')
  await expect(rows.nth(1)).toContainText(zhT('Sent', {}, 'delivery'))
  await expect(rows.nth(1)).toContainText(zhT('Test message'))
  await scan(page)
  await page.keyboard.press('Escape')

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

/** A channel as the website's form sends it (src/api/model/system.ts, `ChannelInput`). */
interface ChannelInput {
  name: string
  enabled: boolean
  settings: { kind: string } & Record<string, string | number | null>
}

test('the five kinds of channel offered are the ones the server sends through', async ({
  page,
  server,
}) => {
  await setUpServer(page, server)
  await page.goto('/settings/system/notifications')
  await page
    .getByRole('button', { name: zhT('Add a channel') })
    .first()
    .click()
  const dialog = page.getByRole('dialog', { name: zhT('Add a channel') })
  await dialog.getByRole('combobox', { name: zhT('Kind') }).click()
  await expect(page.getByRole('option')).toHaveCount(5)
  for (const kind of ['ntfy', zhT('Email'), 'Telegram', 'Discord', zhT('Webhook')]) {
    await expect(page.getByRole('option', { name: kind, exact: true })).not.toHaveAttribute(
      'aria-disabled',
    )
  }
  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')
  // Each kind, as the website sends it, is taken by the server.
  const kinds: ChannelInput['settings'][] = [
    { kind: 'ntfy', serverUrl: 'https://ntfy.example.com', topic: 'family', token: null },
    {
      kind: 'email',
      host: 'smtp.example.com',
      port: 587,
      security: 'starttls',
      username: null,
      password: null,
      from: 'vault@example.com',
    },
    {
      kind: 'telegram',
      chatId: '-1001234567890',
      botToken: '123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11',
    },
    { kind: 'discord', webhookUrl: 'https://discord.com/api/webhooks/1/abc' },
    { kind: 'webhook', url: 'https://hooks.example.com/in', secret: null },
  ]
  for (const settings of kinds) {
    const answer = await callApi(page, 'POST', '/settings/notification-channels', {
      name: `A ${settings.kind} channel`,
      enabled: true,
      settings,
    } satisfies ChannelInput)
    expect(answer.status, `${settings.kind}: ${JSON.stringify(answer.body)}`).toBe(201)
  }
  await page.reload()
  for (const settings of kinds) {
    await expect(page.getByText(`A ${settings.kind} channel`)).toBeVisible()
  }
  await scan(page)

  // A user's own channels: all off until turned on; email needs an address of one's own.
  await page.goto('/settings/notifications')
  const email = page.getByRole('switch', { name: /A email channel/ })
  await expect(email).toHaveAttribute('aria-checked', 'false')
  const ntfy = page.getByRole('switch', { name: /A ntfy channel/ })
  await expect(ntfy).toHaveAttribute('aria-checked', 'false')
  await ntfy.click()
  await expect(ntfy).toHaveAttribute('aria-checked', 'true')
  const field = page.getByRole('textbox', { name: zhT('Your email address') })
  await field.fill('ming@example.com')
  await field.press('Enter')
  await expect(email).toHaveAttribute('aria-checked', 'true')
  const mine = await callApi<{
    items: { kind: string; enabled: boolean; address: string | null }[]
  }>(page, 'GET', '/me/notification-channels')
  expect(mine.body.items.find((c) => c.kind === 'email')).toMatchObject({
    enabled: true,
    address: 'ming@example.com',
  })
  await scan(page)
})

test('channels added in the dialog are taken as the website sends them, and the server’s errors show where they belong', async ({
  page,
  server,
  api,
}) => {
  api.expect(
    '422 POST /api/v1/settings/notification-channels validation.failed settings.botToken=value.invalid',
    '409 PATCH /api/v1/me/notification-channels/',
    '422 PATCH /api/v1/me/notification-channels/',
  )
  await setUpServer(page, server)
  await page.goto('/settings/system/notifications')

  // Telegram: a bot token the server refuses is marked at its field; a good one is taken.
  await page
    .getByRole('button', { name: zhT('Add a channel') })
    .first()
    .click()
  let dialog = page.getByRole('dialog', { name: zhT('Add a channel') })
  await dialog.getByRole('combobox', { name: zhT('Kind') }).click()
  await page.getByRole('option', { name: 'Telegram' }).click()
  await dialog.getByLabel(zhT('Name'), { exact: true }).fill('Family chat')
  await dialog.getByLabel(zhT('Bot token')).fill('123')
  await dialog.getByLabel(zhT('Chat ID')).fill('-1001234567890')
  await dialog.getByRole('button', { name: zhT('Add', {}, 'channel') }).click()
  await expect(dialog.getByLabel(zhT('Bot token'))).toHaveAttribute('aria-invalid', 'true')
  await expect(dialog.getByLabel(zhT('Chat ID'))).not.toHaveAttribute('aria-invalid', 'true')
  await scan(page)
  await dialog.getByLabel(zhT('Bot token')).fill('123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11')
  await dialog.getByRole('button', { name: zhT('Add', {}, 'channel') }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByText('Family chat')).toBeVisible()

  // Email, from the form's own defaults (security and port).
  await page
    .getByRole('button', { name: zhT('Add a channel') })
    .first()
    .click()
  dialog = page.getByRole('dialog', { name: zhT('Add a channel') })
  await dialog.getByRole('combobox', { name: zhT('Kind') }).click()
  await page.getByRole('option', { name: zhT('Email') }).click()
  await dialog.getByLabel(zhT('Name'), { exact: true }).fill('Family mail')
  await dialog.getByLabel(zhT('Mail server (SMTP)')).fill('smtp.example.com')
  await dialog.getByLabel(zhT('From')).fill('vault@example.com')
  await dialog.getByRole('button', { name: zhT('Add', {}, 'channel') }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByText('Family mail')).toBeVisible()

  // A person's own channels: email can't be turned on without an address of one's own,
  // an address the server refuses is marked at its field, and a good one turns it on.
  await page.goto('/settings/notifications')
  const email = page.getByRole('switch', { name: /Family mail/ })
  await expect(email).toHaveAttribute('aria-checked', 'false')
  await email.click()
  await expect(
    page.getByText(zhT('Enter your email address for this channel first.')),
  ).toBeVisible()
  await expect(email).toHaveAttribute('aria-checked', 'false')
  const field = page.getByRole('textbox', { name: zhT('Your email address') })
  // The browser takes it; the server wants a dot in the domain.
  await field.fill('ming@localhost')
  await field.press('Enter')
  await expect(field).toHaveAttribute('aria-invalid', 'true')
  await expect(
    page.getByText(zhT('Enter an email address such as name@example.com.')),
  ).toBeVisible()
  await scan(page)
  await field.fill('ming@example.com')
  await field.press('Enter')
  await expect(email).toHaveAttribute('aria-checked', 'true')
  await expect(page.getByText(zhT('To {address}', { address: 'ming@example.com' }))).toBeVisible()
  // Telegram goes to the shared chat until one's own is given.
  const telegram = page.getByRole('switch', { name: /Family chat/ })
  await telegram.click()
  await expect(telegram).toHaveAttribute('aria-checked', 'true')
  await expect(
    page.getByText(zhT('To the shared {address}', { address: '-1001234567890' })),
  ).toBeVisible()
})
