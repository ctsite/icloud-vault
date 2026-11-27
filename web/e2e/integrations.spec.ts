import type { Page } from '@playwright/test'

import { callApi, morning } from './admin-api'
import {
  enT,
  expect,
  expectNoHorizontalScroll,
  open,
  scan,
  test,
  zhT,
  type Translate,
} from './fixtures'

function toastText(page: Page, text: string) {
  return page.getByText(text, { exact: true })
}

function deliveries(page: Page) {
  return page
    .getByRole('region', { name: /Scene tagging service|Family frame|Faces/ })
    .locator('tbody tr')
}

async function asDrawn(page: Page, tr: Translate) {
  await open(page, '/settings/integrations', 'super-admin')
  await expect(page.getByRole('heading', { level: 1, name: tr('Integrations') })).toBeVisible()
  const hooks = page.getByRole('list', { name: tr('Webhooks') })
  const scene = hooks.getByRole('link', { name: /Scene tagging service/ })
  await expect(scene).toHaveAttribute('aria-current', 'true')
  await expect(scene).toContainText(tr === zhT ? zhT('OK', {}, 'status') : 'OK')
  await expect(hooks.getByRole('link', { name: /Family frame/ })).toContainText(
    tr('Delivery failed'),
  )
  const detail = page.getByRole('region', { name: 'Scene tagging service' })
  await expect(detail).toContainText(
    tr('{accounts}; {media}', {
      accounts: tr === zhT ? "Ming's iCloud、Meiling's iCloud" : "Ming's iCloud, Meiling's iCloud",
      media: tr('photos only'),
    }),
  )
  await expect(deliveries(page)).toHaveCount(6)
  await expect(deliveries(page).nth(2)).toContainText(tr('Timed out'))
  await expect(deliveries(page).nth(2)).toContainText(
    tr('{response}; tries again in {minutes} minutes', {
      response: tr('Timed out'),
      minutes: 5,
    }),
  )
  const tokens = page.getByRole('region', { name: tr('API tokens') }).locator('tbody tr')
  await expect(tokens).toHaveCount(3)
  await expect(tokens.filter({ hasText: 'Face detection' })).toContainText(tr('Not used yet'))
  await expect(tokens.filter({ hasText: 'Family frame' })).toContainText(tr("Doesn't expire"))
  await expect(tokens.filter({ hasText: 'Scene tags' })).toContainText('annotations:write')
  await expectNoHorizontalScroll(page)
}

test.describe('integrations', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.install({ time: morning })
  })

  test('lists webhooks, their deliveries and the API tokens as drawn', async ({ page }) => {
    await asDrawn(page, zhT)
    await scan(page)
  })

  test('sends a test event, whose result shows by itself', async ({ page }) => {
    await open(page, '/settings/integrations', 'super-admin')
    await page.getByRole('button', { name: zhT('Send a test event') }).click()
    await expect(
      toastText(page, zhT('Sent a test event to “{name}”', { name: 'Scene tagging service' })),
    ).toBeVisible()
    const row = deliveries(page).first()
    await expect(row).toContainText('webhook.test')
    await page.clock.runFor(3000)
    await expect(row).toContainText('200')
    await expect(row).toContainText('ok')
  })

  test('sends a failed delivery again, and shows the retry', async ({ page }) => {
    await open(page, '/settings/integrations?webhook=wh_2', 'super-admin')
    const detail = page.getByRole('region', { name: 'Family frame' })
    const failed = detail.locator('tbody tr').first()
    await expect(failed).toContainText(
      zhT('{response}; gave up after {attempts} tries', {
        response: 'Service Unavailable',
        attempts: 5,
      }),
    )
    const rows = await detail.locator('tbody tr').count()
    await failed.getByRole('button', { name: /sync\.completed/ }).click()
    await expect(toastText(page, zhT('Sent again'))).toBeVisible()
    // The same delivery is queued again (its tries from 0); its last answer stays until the next try.
    await page.clock.runFor(3000)
    await expect(detail.locator('tbody tr')).toHaveCount(rows)
    await expect(detail.locator('tbody tr').first()).toContainText('Service Unavailable')
    await expect(detail.locator('tbody tr').first()).not.toContainText(
      zhT('{response}; gave up after {attempts} tries', {
        response: 'Service Unavailable',
        attempts: 5,
      }),
    )
  })

  test('adds a webhook, says what is missing, and shows the signing secret once', async ({
    page,
  }) => {
    await open(page, '/settings/integrations', 'admin')
    await page.getByRole('button', { name: zhT('Add webhook') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Add webhook') })
    await dialog.getByLabel(zhT('Address')).fill('ftp://faces')
    await dialog.getByRole('checkbox', { name: 'asset.added' }).uncheck()
    await dialog.getByRole('checkbox', { name: 'sync.completed' }).uncheck()
    await dialog.getByRole('button', { name: zhT('Add webhook') }).click()
    await expect(dialog.getByText(zhT('Enter a name.'))).toBeVisible()
    await expect(
      dialog.getByText(zhT('Enter a web address that starts with https:// or http://.')),
    ).toBeVisible()
    await expect(dialog.getByText(zhT('Choose at least one event.'))).toBeVisible()
    await expect(dialog.getByText(zhT('Choose at least one iCloud account.'))).toBeVisible()
    await scan(page)
    await dialog.getByLabel(zhT('Name')).fill('Faces')
    await dialog.getByLabel(zhT('Address')).fill('https://faces.example.com/in')
    await dialog.getByRole('checkbox', { name: 'asset.added' }).check()
    await dialog.getByRole('checkbox', { name: "Meiling's iCloud" }).check()
    await dialog.getByRole('radio', { name: zhT('Photos only') }).click()
    await dialog.getByRole('button', { name: zhT('Add webhook') }).click()
    const done = page.getByRole('dialog', { name: zhT('Added “{name}”', { name: 'Faces' }) })
    await expect(done.getByLabel(zhT('Signing secret'))).toHaveValue(/^whsec_/)
    await done.getByRole('button', { name: zhT('Done') }).click()
    const card = page.getByRole('link', { name: /Faces/ })
    await expect(card).toHaveAttribute('aria-current', 'true')
    await expect(card).toContainText(zhT('Nothing sent yet'))
    await expect(
      page.getByText(zhT('Nothing has been sent yet. Send a test event to try the address.')),
    ).toBeVisible()
  })

  test('turns a webhook off, and removes one', async ({ page }) => {
    await open(page, '/settings/integrations?webhook=wh_2', 'super-admin')
    const detail = page.getByRole('region', { name: 'Family frame' })
    await detail.getByRole('button', { name: zhT('Edit', {}, 'webhook') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Edit webhook') })
    await dialog.getByRole('switch', { name: zhT('Send events') }).click()
    await dialog.getByRole('button', { name: zhT('Save') }).click()
    await expect(toastText(page, zhT('Saved “{name}”', { name: 'Family frame' }))).toBeVisible()
    await expect(page.getByRole('link', { name: /Family frame/ })).toContainText(
      zhT('Disabled', {}, 'status'),
    )
    await expect(detail.getByRole('button', { name: zhT('Send a test event') })).toBeDisabled()
    await detail.getByRole('button', { name: zhT('Edit', {}, 'webhook') }).click()
    await page.getByRole('button', { name: zhT('Remove webhook') }).click()
    await page
      .getByRole('alertdialog', { name: zhT('Remove “{name}”?', { name: 'Family frame' }) })
      .getByRole('button', { name: zhT('Remove webhook') })
      .click()
    await expect(toastText(page, zhT('Removed “{name}”', { name: 'Family frame' }))).toBeVisible()
    await expect(page.getByRole('link', { name: /Family frame/ })).toHaveCount(0)
  })

  test('creates a token shown once, and revokes one', async ({ page }) => {
    await open(page, '/settings/integrations', 'admin')
    await page.getByRole('button', { name: zhT('Create token') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Create token') })
    await dialog.getByLabel(zhT('Name')).fill('Face tags')
    await dialog.getByRole('checkbox', { name: /annotations:write/ }).check()
    await expect(dialog.getByLabel(zhT('Namespace for its annotations'))).toHaveValue('face-tags')
    await dialog.getByRole('checkbox', { name: "Meiling's iCloud" }).check()
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Create token') }).click()
    await expect(
      page.getByText(zhT('Created the token “{name}”.', { name: 'Face tags' })),
    ).toBeVisible()
    const secret = await page.getByLabel(zhT('The new token')).inputValue()
    expect(secret).toMatch(/^icv_[A-Za-z0-9]{32}$/)
    await page.getByRole('button', { name: zhT('Copy'), exact: true }).click()
    await expect(toastText(page, zhT('Copied'))).toBeVisible()
    await page.getByRole('button', { name: zhT("I've copied it, close") }).click()
    await expect(page.getByLabel(zhT('The new token'))).toHaveCount(0)
    const row = page.getByRole('row').filter({ hasText: 'Face tags' })
    await expect(row).toContainText(`${secret.slice(0, 8)}…`)
    await expect(row).not.toContainText(secret)
    await row.getByRole('button', { name: zhT('Revoke “{name}”', { name: 'Face tags' }) }).click()
    await page
      .getByRole('alertdialog', { name: zhT('Revoke “{name}”?', { name: 'Face tags' }) })
      .getByRole('button', { name: zhT('Revoke') })
      .click()
    await expect(toastText(page, zhT('Revoked “{name}”', { name: 'Face tags' }))).toBeVisible()
    await expect(page.getByRole('row').filter({ hasText: 'Face tags' })).toHaveCount(0)
  })

  test('offers only accounts the administrator can see, and the API refuses others', async ({
    page,
  }) => {
    await open(page, '/settings/integrations', 'admin')
    await page.getByRole('button', { name: zhT('Create token') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Create token') })
    await expect(dialog.getByRole('checkbox', { name: "Ming's iCloud", exact: true })).toBeVisible()
    await expect(dialog.getByRole('checkbox', { name: "Meiling's iCloud" })).toBeVisible()
    await expect(dialog.getByRole('checkbox', { name: "Dad's iCloud" })).toHaveCount(0)
    await dialog.getByRole('button', { name: zhT('Create token') }).click()
    await expect(dialog.getByText(zhT('Enter a name.'))).toBeVisible()
    await expect(dialog.getByText(zhT('Choose at least one iCloud account.'))).toBeVisible()
    expect(
      await callApi(page, 'POST', '/tokens', {
        name: 'Peek',
        scopes: ['catalog:read'],
        accounts: ['a_dad'],
      }),
    ).toMatchObject({ status: 403, body: { code: 'integration.account_not_visible' } })
  })

  test('is only for administrators, and the API refuses others', async ({ page }) => {
    await open(page, '/', 'user')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
    await page.goto('/settings/integrations')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Only administrators can see this page') }),
    ).toBeVisible()
    expect(await callApi(page, 'GET', '/tokens')).toMatchObject({ status: 403 })
    expect(await callApi(page, 'GET', '/webhooks')).toMatchObject({ status: 403 })
  })

  test('says so when there are no webhooks or tokens yet', async ({ page }) => {
    await open(page, '/settings/integrations', 'admin', 'integrations-empty')
    await expect(page.getByRole('heading', { name: zhT('No webhooks yet') })).toBeVisible()
    await expect(page.getByRole('heading', { name: zhT('No API tokens yet') })).toBeVisible()
    await scan(page)
  })

  test('works by keyboard: adding a webhook, then its secret', async ({ page }) => {
    await open(page, '/settings/integrations', 'super-admin')
    await page.getByRole('button', { name: zhT('Add webhook') }).focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: zhT('Add webhook') })
    await expect(dialog.getByLabel(zhT('Name'))).toBeFocused()
    await page.keyboard.type('Keyboard hook')
    await page.keyboard.press('Tab')
    await expect(dialog.getByLabel(zhT('Address'))).toBeFocused()
    await page.keyboard.press('ControlOrMeta+A')
    await page.keyboard.type('https://keys.example.com/in')
    // On through the events to the first account.
    const account = dialog.getByRole('checkbox', { name: "Ming's iCloud", exact: true })
    for (let i = 0; i < 12; i += 1) {
      if (await account.evaluate((el) => el === document.activeElement)) break
      await page.keyboard.press('Tab')
    }
    await expect(account).toBeFocused()
    await page.keyboard.press('Space')
    await dialog.getByLabel(zhT('Name')).focus()
    await page.keyboard.press('Enter')
    const done = page.getByRole('dialog', {
      name: zhT('Added “{name}”', { name: 'Keyboard hook' }),
    })
    await expect(done.getByLabel(zhT('Signing secret'))).toHaveValue(/^whsec_/)
    await done.getByRole('button', { name: zhT('Done') }).focus()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('link', { name: /Keyboard hook/ })).toHaveAttribute(
      'aria-current',
      'true',
    )
  })

  test('works by keyboard: creating a token', async ({ page }) => {
    await open(page, '/settings/integrations', 'super-admin')
    await page.getByRole('button', { name: zhT('Create token') }).focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: zhT('Create token') })
    await expect(dialog.getByLabel(zhT('Name'))).toBeFocused()
    await page.keyboard.type('Keyboard')
    // Through the permissions to the first account.
    const account = dialog.getByRole('checkbox', { name: "Ming's iCloud", exact: true })
    for (let i = 0; i < 8; i += 1) {
      if (await account.evaluate((el) => el === document.activeElement)) break
      await page.keyboard.press('Tab')
    }
    await expect(account).toBeFocused()
    await page.keyboard.press('Space')
    await expect(account).toBeChecked()
    await dialog.getByLabel(zhT('Name')).focus()
    await page.keyboard.press('Enter')
    await expect(page.getByLabel(zhT('The new token'))).toHaveValue(/^icv_/)
  })
})

test.describe('integrations, dark', () => {
  test.use({ colorScheme: 'dark' })
  test('passes the accessibility scan', async ({ page }) => {
    await page.clock.install({ time: morning })
    await asDrawn(page, zhT)
    await scan(page)
  })
})

test.describe('integrations in English', () => {
  test.use({ locale: 'en-US' })
  test('lists webhooks, deliveries and tokens', async ({ page }) => {
    await page.clock.install({ time: morning })
    await asDrawn(page, enT)
    await scan(page)
  })
})
